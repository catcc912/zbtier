use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct NetworkMetrics {
    pub latency_ms: Option<f64>,
    pub loss_percent: Option<f64>,
    pub download_rate: f64,
    pub upload_rate: f64,
    pub downloaded: u64,
    pub uploaded: u64,
    pub peer_count: usize,
    pub users: Vec<PeerInfo>,
}

#[derive(Clone, Debug, Default)]
pub struct PeerInfo {
    pub hostname: String,
    pub ipv4: String,
    pub latency_ms: Option<f64>,
    pub loss_percent: Option<f64>,
    pub received: String,
    pub sent: String,
    pub connection: String,
    pub version: String,
    pub local: bool,
}

pub struct Monitor {
    stop: Arc<AtomicBool>,
}

impl Monitor {
    pub fn start(
        cli: PathBuf,
        rpc_port: u16,
        sender: Sender<Result<NetworkMetrics, String>>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        thread::spawn(move || {
            let mut previous: Option<(Instant, u64, u64)> = None;
            while !worker_stop.load(Ordering::Relaxed) {
                let sampled = sample(&cli, rpc_port).map(|mut metrics| {
                    let now = Instant::now();
                    if let Some((last_time, last_rx, last_tx)) = previous {
                        let seconds = now.duration_since(last_time).as_secs_f64().max(0.001);
                        metrics.download_rate =
                            metrics.downloaded.saturating_sub(last_rx) as f64 / seconds;
                        metrics.upload_rate =
                            metrics.uploaded.saturating_sub(last_tx) as f64 / seconds;
                    }
                    previous = Some((now, metrics.downloaded, metrics.uploaded));
                    metrics
                });
                if sender.send(sampled).is_err() {
                    break;
                }
                for _ in 0..20 {
                    if worker_stop.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        });
        Self { stop }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn sample(cli: &PathBuf, rpc_port: u16) -> Result<NetworkMetrics, String> {
    let peer = run_json(cli, rpc_port, "peer")?;
    let stats = run_json(cli, rpc_port, "stats")?;
    let peers = peer
        .as_array()
        .ok_or_else(|| "EasyTier peer JSON 格式错误".to_string())?;
    let users: Vec<_> = peers.iter().map(peer_info).collect();
    let remote: Vec<_> = users.iter().filter(|peer| !peer.local).collect();
    let latencies: Vec<_> = remote.iter().filter_map(|peer| peer.latency_ms).collect();
    let losses: Vec<_> = remote.iter().filter_map(|peer| peer.loss_percent).collect();
    let downloaded = metric_sum(&stats, &["traffic_bytes_self_rx", "traffic_bytes_rx"]);
    let uploaded = metric_sum(&stats, &["traffic_bytes_self_tx", "traffic_bytes_tx"]);
    Ok(NetworkMetrics {
        latency_ms: average(&latencies),
        loss_percent: average(&losses),
        downloaded,
        uploaded,
        peer_count: remote.len(),
        users,
        ..Default::default()
    })
}

fn peer_info(peer: &Value) -> PeerInfo {
    let text = |name| {
        peer.get(name)
            .and_then(Value::as_str)
            .unwrap_or("-")
            .to_owned()
    };
    PeerInfo {
        hostname: text("hostname"),
        ipv4: text("ipv4"),
        latency_ms: peer
            .get("lat_ms")
            .and_then(Value::as_str)
            .and_then(parse_number),
        loss_percent: peer
            .get("loss_rate")
            .and_then(Value::as_str)
            .and_then(parse_percent),
        received: text("rx_bytes"),
        sent: text("tx_bytes"),
        connection: text("tunnel_proto"),
        version: text("version"),
        local: peer.get("cost").and_then(Value::as_str) == Some("Local"),
    }
}

fn run_json(cli: &PathBuf, rpc_port: u16, command: &str) -> Result<Value, String> {
    let mut process = Command::new(cli);
    process
        .args([
            "--rpc-portal",
            &format!("127.0.0.1:{rpc_port}"),
            "--output",
            "json",
            command,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        process.creation_flags(0x08000000);
    }
    let output = process
        .output()
        .map_err(|error| format!("无法运行 EasyTier CLI：{error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("EasyTier JSON 解析失败：{error}"))
}

fn metric_sum(stats: &Value, names: &[&str]) -> u64 {
    stats
        .as_array()
        .into_iter()
        .flatten()
        .filter(|metric| {
            metric
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| names.contains(&name))
        })
        .filter_map(|metric| metric.get("value").and_then(Value::as_u64))
        .sum()
}

fn parse_number(value: &str) -> Option<f64> {
    value.trim().parse().ok()
}

fn parse_percent(value: &str) -> Option<f64> {
    parse_number(value.trim().trim_end_matches('%'))
}

fn average(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_peer_numbers() {
        assert_eq!(parse_number("32.76"), Some(32.76));
        assert_eq!(parse_percent("0.5%"), Some(0.5));
        assert_eq!(parse_number("-"), None);
    }

    #[test]
    fn sums_selected_metrics() {
        let value: Value = serde_json::from_str(
            r#"[{"name":"traffic_bytes_self_rx","value":10},{"name":"traffic_bytes_rx","value":5},{"name":"other","value":99}]"#,
        )
        .unwrap();
        assert_eq!(
            metric_sum(&value, &["traffic_bytes_self_rx", "traffic_bytes_rx"]),
            15
        );
    }
}
