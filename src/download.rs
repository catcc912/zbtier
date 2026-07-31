use std::{
    fs::{self, File},
    io::{self, Cursor, Read},
    path::PathBuf,
    sync::mpsc::Sender,
    thread,
    time::{Duration, Instant},
};

use crate::core::{app_dir, core_path};

const DOWNLOAD_PAGE: &str = "https://easytier.cn/guide/download.html";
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
    Done(PathBuf),
    Error(String),
}

pub fn download_easytier(sender: Sender<DownloadEvent>) {
    thread::spawn(move || {
        if let Err(error) = download(&sender) {
            let _ = sender.send(DownloadEvent::Error(error));
        }
    });
}

fn download(sender: &Sender<DownloadEvent>) -> Result<(), String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("zbtier/0.2")
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|error| error.to_string())?;
    sender
        .send(DownloadEvent::Status("正在获取 EasyTier 最新版本…".into()))
        .ok();
    let page = client
        .get(DOWNLOAD_PAGE)
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| format!("无法访问 EasyTier 官网：{error}"))?
        .text()
        .map_err(|error| error.to_string())?;
    let direct = find_package_url(&page)?;

    sender
        .send(DownloadEvent::Status("正在测试官网提供的下载通道…".into()))
        .ok();
    let channel = fastest_channel(&client, &direct)?;
    let url = format!("{channel}{direct}");
    let label = if channel.is_empty() {
        "GitHub 直连"
    } else {
        channel
    };
    sender
        .send(DownloadEvent::Status(format!("已选择 {label}，正在下载…")))
        .ok();

    let bytes = client
        .get(&url)
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| format!("下载失败：{error}"))?
        .bytes()
        .map_err(|error| error.to_string())?;
    sender
        .send(DownloadEvent::Status("正在解压 EasyTier…".into()))
        .ok();
    extract_runtime(&bytes)?;
    sender.send(DownloadEvent::Done(core_path())).ok();
    Ok(())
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
        .ok_or_else(|| "所有 EasyTier 下载通道均不可用".into())
}

fn find_package_url(page: &str) -> Result<String, String> {
    let os = match std::env::consts::OS {
        "windows" => "windows",
        "linux" => "linux",
        "macos" => "macos",
        other => return Err(format!("暂不支持系统：{other}")),
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        "arm" => "arm",
        other => return Err(format!("暂不支持架构：{other}")),
    };
    let needle = format!("easytier-{os}-{arch}-v");
    let start = page
        .find(&needle)
        .ok_or_else(|| "官网未提供当前平台下载包".to_string())?;
    let before = &page[..start];
    let url_start = before
        .rfind("https://github.com/")
        .ok_or_else(|| "无法解析下载地址".to_string())?;
    let rest = &page[url_start..];
    let end = rest.find(['\"', '\'', '<', ' ']).unwrap_or(rest.len());
    let url = rest[..end].replace("&amp;", "&");
    if !url.ends_with(".zip") {
        return Err("官网 EasyTier 下载地址格式异常".into());
    }
    Ok(url)
}

fn extract_runtime(bytes: &[u8]) -> Result<(), String> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|error| format!("压缩包损坏：{error}"))?;
    let install = app_dir().join("easytier");
    let staging = app_dir().join("easytier.download");
    let backup = app_dir().join("easytier.backup");
    if staging.exists() {
        fs::remove_dir_all(&staging).map_err(|error| error.to_string())?;
    }
    fs::create_dir_all(&staging).map_err(|error| error.to_string())?;

    for index in 0..archive.len() {
        let mut input = archive.by_index(index).map_err(|error| error.to_string())?;
        let Some(path) = input.enclosed_name() else {
            continue;
        };
        let relative: PathBuf = path.components().skip(1).collect();
        if relative.as_os_str().is_empty() {
            continue;
        }
        let target = staging.join(relative);
        if input.is_dir() {
            fs::create_dir_all(&target).map_err(|error| error.to_string())?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let mut output = File::create(&target).map_err(|error| error.to_string())?;
        io::copy(&mut input, &mut output).map_err(|error| error.to_string())?;
    }

    let staged_core = staging.join(if cfg!(windows) {
        "easytier-core.exe"
    } else {
        "easytier-core"
    });
    if !staged_core.is_file() {
        fs::remove_dir_all(&staging).ok();
        return Err("压缩包中没有 easytier-core".into());
    }
    if cfg!(windows) && !staging.join("Packet.dll").is_file() {
        fs::remove_dir_all(&staging).ok();
        return Err("EasyTier Windows 运行库 Packet.dll 缺失".into());
    }

    if backup.exists() {
        fs::remove_dir_all(&backup).map_err(|error| error.to_string())?;
    }
    if install.exists() {
        fs::rename(&install, &backup)
            .map_err(|error| format!("无法更新正在使用的 EasyTier：{error}"))?;
    }
    if let Err(error) = fs::rename(&staging, &install) {
        if backup.exists() {
            let _ = fs::rename(&backup, &install);
        }
        return Err(format!("安装 EasyTier 失败：{error}"));
    }
    if backup.exists() {
        fs::remove_dir_all(backup).ok();
    }
    let legacy = app_dir().join(if cfg!(windows) {
        "easytier-core.exe"
    } else {
        "easytier-core"
    });
    if legacy.exists() {
        fs::remove_file(legacy).ok();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(core_path(), fs::Permissions::from_mode(0o755))
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_official_download_link() {
        let page = r#"href="https://github.com/EasyTier/EasyTier/releases/download/v2.6.4/easytier-windows-x86_64-v2.6.4.zip""#;
        if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            assert!(find_package_url(page).unwrap().ends_with("v2.6.4.zip"));
        }
    }
}
