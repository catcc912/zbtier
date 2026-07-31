use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::mpsc::Sender,
    thread,
    time::{Duration, Instant},
};

use crate::core::app_dir;

const MIRRORS: [&str; 6] = [
    "",
    "https://ghfast.top/",
    "https://v6.gh-proxy.org/",
    "https://hk.gh-proxy.org/",
    "https://cdn.gh-proxy.org/",
    "https://edgeone.gh-proxy.org/",
];

pub enum DownloadEvent {
    Status(String),
    Progress { downloaded: u64, total: Option<u64> },
    Done(PathBuf),
    Error(String),
}

pub fn download_release(url: String, sender: Sender<DownloadEvent>) {
    thread::spawn(move || {
        if let Err(error) = download(&url, &sender) {
            let _ = sender.send(DownloadEvent::Error(error));
        }
    });
}

fn download(direct: &str, sender: &Sender<DownloadEvent>) -> Result<(), String> {
    let direct = validate_release_url(direct)?;
    let client = reqwest::blocking::Client::builder()
        .user_agent("zbtier/0.3")
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|error| error.to_string())?;

    sender
        .send(DownloadEvent::Status("正在测试 GitHub 加速通道…".into()))
        .ok();
    let channel = fastest_channel(&client, &direct)?;
    let url = format!("{channel}{direct}");
    let label = if channel.is_empty() {
        "GitHub 直连"
    } else {
        channel
    };
    sender
        .send(DownloadEvent::Status(format!(
            "已选择 {label}，正在下载 Release 文件…"
        )))
        .ok();

    let mut response = client
        .get(&url)
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| format!("下载失败：{error}"))?;
    let downloads = app_dir().join("downloads");
    fs::create_dir_all(&downloads).map_err(|error| format!("无法创建下载目录：{error}"))?;
    let file_name = release_file_name(&direct)?;
    let target = downloads.join(file_name);
    let temporary = target.with_extension("download");
    let mut output =
        fs::File::create(&temporary).map_err(|error| format!("无法创建下载文件：{error}"))?;
    let total = response.content_length();
    let mut downloaded = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];
    sender
        .send(DownloadEvent::Progress { downloaded, total })
        .ok();
    loop {
        let read = response
            .read(&mut buffer)
            .map_err(|error| format!("读取下载数据失败：{error}"))?;
        if read == 0 {
            break;
        }
        output
            .write_all(&buffer[..read])
            .map_err(|error| format!("保存下载文件失败：{error}"))?;
        downloaded += read as u64;
        sender
            .send(DownloadEvent::Progress { downloaded, total })
            .ok();
    }
    output.flush().map_err(|error| error.to_string())?;
    if target.exists() {
        fs::remove_file(&target).map_err(|error| format!("无法替换已有文件：{error}"))?;
    }
    fs::rename(&temporary, &target).map_err(|error| format!("完成下载失败：{error}"))?;
    sender.send(DownloadEvent::Done(target)).ok();
    Ok(())
}

fn validate_release_url(value: &str) -> Result<String, String> {
    let url = url::Url::parse(value.trim()).map_err(|_| "请输入完整的 GitHub Release 文件地址")?;
    if url.scheme() != "https" || url.host_str() != Some("github.com") {
        return Err("仅支持 https://github.com/... 的 Release 文件地址".into());
    }
    let segments: Vec<_> = url
        .path_segments()
        .into_iter()
        .flatten()
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.len() < 6 || segments[2] != "releases" || segments[3] != "download" {
        return Err("地址必须是 GitHub Releases 的具体文件链接".into());
    }
    Ok(url.to_string())
}

fn release_file_name(url: &str) -> Result<String, String> {
    url::Url::parse(url)
        .ok()
        .and_then(|url| {
            url.path_segments()
                .and_then(|segments| segments.filter(|segment| !segment.is_empty()).next_back())
                .map(str::to_owned)
        })
        .filter(|name| name != "." && name != ".." && !name.contains(['/', '\\']))
        .ok_or_else(|| "无法从地址识别文件名".into())
}

fn fastest_channel(
    client: &reqwest::blocking::Client,
    direct: &str,
) -> Result<&'static str, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    for mirror in MIRRORS {
        let client = client.clone();
        let sender = sender.clone();
        let url = format!("{mirror}{direct}");
        thread::spawn(move || {
            let start = Instant::now();
            let result = client
                .get(url)
                .header(reqwest::header::RANGE, "bytes=0-65535")
                .timeout(Duration::from_secs(8))
                .send()
                .and_then(|mut response| {
                    response.error_for_status_ref()?;
                    let mut buffer = [0_u8; 32 * 1024];
                    let _ = response.read(&mut buffer);
                    Ok(())
                });
            if result.is_ok() {
                let _ = sender.send((mirror, start.elapsed()));
            }
        });
    }
    drop(sender);
    receiver
        .iter()
        .min_by_key(|(_, elapsed)| *elapsed)
        .map(|(mirror, _)| mirror)
        .ok_or_else(|| "所有 GitHub 下载通道均不可用".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_release_asset_url() {
        let url = "https://github.com/EasyTier/EasyTier/releases/download/v2.6.4/file.zip";
        assert!(validate_release_url(url).is_ok());
        assert_eq!(release_file_name(url).unwrap(), "file.zip");
    }

    #[test]
    fn rejects_repository_page() {
        assert!(validate_release_url("https://github.com/EasyTier/EasyTier").is_err());
    }
}
