use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread,
    time::{Duration, Instant},
};

use crate::embedded::InstanceHandle;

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
    pub fn start(handle: InstanceHandle, sender: Sender<Result<NetworkMetrics, String>>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        thread::spawn(move || {
            let mut previous = None;
            while !worker_stop.load(Ordering::Relaxed) {
                let now = Instant::now();
                let sampled = sample(&handle).map(|mut metrics| {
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

fn sample(handle: &InstanceHandle) -> Result<NetworkMetrics, String> {
    let instance = handle.instance();
    if !instance.is_ready() {
        return Err(instance
            .latest_error()
            .unwrap_or_else(|| "EasyTier 实例未运行".into()));
    }

    let peers = handle.block_on(instance.peer_snapshots());
    let routes = handle.block_on(instance.route_snapshots());
    let node = handle.block_on(instance.node_snapshot());
    let snapshots = instance.metric_snapshots();

    let mut users = vec![PeerInfo {
        hostname: node.hostname,
        ipv4: node
            .ipv4_addr
            .map(|address| address.address().to_string())
            .unwrap_or_else(|| "-".into()),
        version: node.version,
        connection: "本机".into(),
        local: true,
        ..Default::default()
    }];

    for route in routes {
        if route.peer_id == node.peer_id {
            continue;
        }
        let connection = peers
            .iter()
            .find(|peer| peer.peer_id == route.peer_id)
            .and_then(|peer| peer.conns.first());
        let stats = connection.and_then(|connection| connection.stats.as_ref());
        users.push(PeerInfo {
            hostname: route.hostname,
            ipv4: route
                .ipv4_addr
                .map(|address| cidr::Ipv4Inet::from(address).address().to_string())
                .unwrap_or_else(|| "-".into()),
            latency_ms: (route.path_latency >= 0).then_some(route.path_latency as f64),
            loss_percent: connection.map(|connection| connection.loss_rate as f64 * 100.0),
            received: format_bytes(stats.map_or(0, |stats| stats.rx_bytes)),
            sent: format_bytes(stats.map_or(0, |stats| stats.tx_bytes)),
            connection: connection
                .and_then(|connection| connection.tunnel.as_ref())
                .map(|tunnel| tunnel.tunnel_type.clone())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "中继".into()),
            version: route.version,
            local: false,
        });
    }

    let remote: Vec<_> = users.iter().filter(|peer| !peer.local).collect();
    let latencies: Vec<_> = remote.iter().filter_map(|peer| peer.latency_ms).collect();
    let losses: Vec<_> = remote.iter().filter_map(|peer| peer.loss_percent).collect();
    let downloaded = metric_sum(&snapshots, &["traffic_bytes_self_rx", "traffic_bytes_rx"]);
    let uploaded = metric_sum(&snapshots, &["traffic_bytes_self_tx", "traffic_bytes_tx"]);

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

fn metric_sum(metrics: &[easytier_core::foundation::stats::MetricSnapshot], names: &[&str]) -> u64 {
    metrics
        .iter()
        .filter(|metric| names.contains(&metric.name_str().as_str()))
        .map(|metric| metric.value)
        .sum()
}

fn average(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_values() {
        assert_eq!(average(&[10.0, 20.0]), Some(15.0));
        assert_eq!(average(&[]), None);
    }

    #[test]
    fn formats_bytes() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KiB");
    }
}
