use std::{
    env,
    fmt::Write as _,
    fs::{self, File},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::SystemTime,
};

pub const HOST_IP: Ipv4Addr = Ipv4Addr::new(10, 114, 114, 1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    pub port: u16,
    pub room: String,
    pub secret: String,
}

impl Invite {
    pub fn new(port: u16) -> Result<Self, String> {
        if port == 0 {
            return Err("端口不能为 0".into());
        }
        let mut random = [0_u8; 20];
        getrandom::fill(&mut random).map_err(|error| format!("生成邀请码失败：{error}"))?;
        Ok(Self {
            port,
            room: hex(&random[..4]),
            secret: hex(&random[4..]),
        })
    }

    pub fn encode(&self) -> String {
        format!("WZB-{:04X}-{}-{}", self.port, self.room, self.secret)
    }

    pub fn decode(code: &str) -> Result<Self, String> {
        let normalized = code.trim().to_ascii_uppercase();
        let parts: Vec<_> = normalized.split('-').collect();
        if parts.len() != 4 || !matches!(parts[0], "WZB" | "ZB1") {
            return Err("邀请码格式错误".into());
        }
        if parts[1].len() != 4 || parts[2].len() != 8 || parts[3].len() != 32 {
            return Err("邀请码长度错误".into());
        }
        if !parts[1..]
            .iter()
            .all(|part| part.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err("邀请码包含非法字符".into());
        }
        let port = u16::from_str_radix(parts[1], 16).map_err(|_| "邀请码端口错误")?;
        if port == 0 {
            return Err("邀请码端口不能为 0".into());
        }
        Ok(Self {
            port,
            room: parts[2].to_ascii_lowercase(),
            secret: parts[3].to_ascii_lowercase(),
        })
    }
}

pub struct Runtime {
    pub child: Child,
    pub rpc_port: u16,
}

pub fn start_host(core: &Path, invite: &Invite, peers: &[String]) -> Result<Runtime, String> {
    start(
        core,
        invite,
        peers,
        [
            "--ipv4".into(),
            HOST_IP.to_string(),
            "--hostname".into(),
            hostname("host"),
            "--private-mode".into(),
            "true".into(),
            "--tcp-whitelist".into(),
            invite.port.to_string(),
            "--udp-whitelist".into(),
            invite.port.to_string(),
        ],
    )
}

pub fn start_join(
    core: &Path,
    invite: &Invite,
    local_port: u16,
    peers: &[String],
) -> Result<Runtime, String> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, local_port))
        .map_err(|_| format!("本地端口 {local_port} 已被占用"))?;
    start(
        core,
        invite,
        peers,
        [
            "--dhcp".into(),
            "true".into(),
            "--hostname".into(),
            hostname("player"),
            "--private-mode".into(),
            "true".into(),
            "--tcp-whitelist".into(),
            "0".into(),
            "--udp-whitelist".into(),
            "0".into(),
            "--port-forward".into(),
            format!("tcp://127.0.0.1:{local_port}/{HOST_IP}:{}", invite.port),
            "--port-forward".into(),
            format!("udp://127.0.0.1:{local_port}/{HOST_IP}:{}", invite.port),
        ],
    )
}

fn start(
    core: &Path,
    invite: &Invite,
    peers: &[String],
    extra: impl IntoIterator<Item = String>,
) -> Result<Runtime, String> {
    if !core.is_file() {
        return Err("请先下载 EasyTier".into());
    }
    if peers.is_empty() {
        return Err("请至少填写一个共享节点".into());
    }
    let rpc_port = free_local_port()?;
    let mut args = vec![
        "--instance-name".into(),
        "default".into(),
        "--network-name".into(),
        format!("zbtier-{}", invite.room),
        "--network-secret".into(),
        invite.secret.clone(),
        "--listeners".into(),
        "0".into(),
        "--rpc-portal".into(),
        format!("127.0.0.1:{rpc_port}"),
    ];
    for peer in peers {
        args.extend(["--peers".into(), peer.clone()]);
    }
    args.extend(extra);
    let log = File::create(app_dir().join("easytier.log"))
        .map_err(|error| format!("无法创建日志：{error}"))?;
    let mut command = Command::new(core);
    command
        .current_dir(core.parent().unwrap_or_else(|| Path::new(".")))
        .args(args)
        .stdin(Stdio::null())
        .stdout(log.try_clone().map_err(|error| error.to_string())?)
        .stderr(log);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("启动 EasyTier 失败：{error}"))?;
    std::thread::sleep(std::time::Duration::from_millis(800));
    if let Some(status) = child
        .try_wait()
        .map_err(|error| format!("检查 EasyTier 状态失败：{error}"))?
    {
        return Err(format_exit(status));
    }
    Ok(Runtime { child, rpc_port })
}

fn free_local_port() -> Result<u16, String> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|error| format!("无法分配监控端口：{error}"))
}

pub fn format_exit(status: std::process::ExitStatus) -> String {
    let log = fs::read_to_string(app_dir().join("easytier.log")).unwrap_or_default();
    let detail = log
        .lines()
        .rev()
        .take(10)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    if detail.is_empty() {
        format!("EasyTier 启动失败：{status}")
    } else {
        format!("EasyTier 启动失败：{status}\n{detail}")
    }
}

pub fn parse_peers(text: &str) -> Vec<String> {
    let mut peers: Vec<_> = text
        .trim_start_matches('\u{feff}')
        .split([',', '\n', '\r', '，'])
        .map(|peer| peer.trim().trim_start_matches('\u{feff}'))
        .filter(|peer| !peer.is_empty())
        .map(str::to_owned)
        .collect();
    peers.sort();
    peers.dedup();
    peers
}

pub fn core_path() -> PathBuf {
    app_dir().join("easytier").join(if cfg!(windows) {
        "easytier-core.exe"
    } else {
        "easytier-core"
    })
}

pub fn cli_path() -> PathBuf {
    app_dir().join("easytier").join(if cfg!(windows) {
        "easytier-cli.exe"
    } else {
        "easytier-cli"
    })
}

pub fn app_dir() -> PathBuf {
    let default = default_app_dir();
    let configured = fs::read_to_string(default.join("runtime-dir.txt"))
        .ok()
        .map(|path| PathBuf::from(path.trim()))
        .filter(|path| path.is_absolute());
    let path = configured.unwrap_or(default);
    let _ = fs::create_dir_all(&path);
    path
}

pub fn set_app_dir(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("运行目录必须是绝对路径".into());
    }
    fs::create_dir_all(path).map_err(|error| format!("无法创建运行目录：{error}"))?;
    let default = default_app_dir();
    fs::create_dir_all(&default).map_err(|error| format!("无法创建配置目录：{error}"))?;
    fs::write(
        default.join("runtime-dir.txt"),
        path.to_string_lossy().as_bytes(),
    )
    .map_err(|error| format!("无法保存运行目录：{error}"))
}

fn default_app_dir() -> PathBuf {
    let base = env::var_os("LOCALAPPDATA")
        .or_else(|| env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(env::temp_dir);
    base.join("zbtier")
}

pub fn detect_lan_port() -> Result<(u16, PathBuf), String> {
    let mut logs = Vec::new();
    for root in search_roots() {
        collect_logs(&root, 0, &mut logs);
    }
    logs.sort_by_key(|path| {
        fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    });
    for path in logs.into_iter().rev() {
        if let Ok(text) = tail(&path, 2 * 1024 * 1024)
            && let Some(port) = parse_lan_port(&text)
            && lan_port_is_listening(port)
        {
            return Ok((port, path));
        }
    }
    Err("未在 Minecraft 日志中找到已开放的 LAN 端口".into())
}

fn lan_port_is_listening(port: u16) -> bool {
    TcpStream::connect_timeout(
        &(Ipv4Addr::LOCALHOST, port).into(),
        std::time::Duration::from_millis(250),
    )
    .is_ok()
}

fn search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(path) = env::current_dir() {
        roots.push(path);
    }
    if let Some(home) = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")) {
        let home = PathBuf::from(home);
        roots.extend([home.join(".minecraft"), home.join("Desktop")]);
    }
    if let Some(appdata) = env::var_os("APPDATA") {
        let appdata = PathBuf::from(appdata);
        roots.extend([
            appdata.join(".minecraft"),
            appdata.join("HMCL"),
            appdata.join("PCL"),
        ]);
    }
    roots.sort();
    roots.dedup();
    roots
}

fn collect_logs(path: &Path, depth: u8, output: &mut Vec<PathBuf>) {
    if depth > 6 || output.len() > 256 || !path.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_logs(&path, depth + 1, output);
        } else if matches!(
            path.file_name().and_then(|name| name.to_str()),
            Some("latest.log" | "debug.log")
        ) {
            output.push(path);
        }
    }
}

fn tail(path: &Path, max: usize) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let start = bytes.len().saturating_sub(max);
    Ok(String::from_utf8_lossy(&bytes[start..]).into_owned())
}

pub fn parse_lan_port(text: &str) -> Option<u16> {
    const MARKERS: [&str; 3] = [
        "Local game hosted on port ",
        "Started serving on ",
        "Starting Minecraft server on ",
    ];
    text.lines().rev().find_map(|line| {
        MARKERS.iter().find_map(|marker| {
            let rest = line.rsplit_once(marker)?.1;
            let digits: String = rest
                .chars()
                .skip_while(|character| !character.is_ascii_digit())
                .take_while(|character| character.is_ascii_digit())
                .collect();
            digits.parse().ok().filter(|port| *port > 0)
        })
    })
}

fn hostname(role: &str) -> String {
    let host = env::var("COMPUTERNAME")
        .or_else(|_| env::var("HOSTNAME"))
        .unwrap_or_else(|_| "minecraft".into());
    let clean: String = host
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || *character == '-')
        .take(24)
        .collect();
    format!(
        "{role}-{}",
        if clean.is_empty() {
            "minecraft"
        } else {
            &clean
        }
    )
}

fn hex(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(output, "{byte:02x}").unwrap();
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_round_trip() {
        let invite = Invite {
            port: 25565,
            room: "12abcdef".into(),
            secret: "0123456789abcdef0123456789abcdef".into(),
        };
        assert!(invite.encode().starts_with("WZB-"));
        assert_eq!(Invite::decode(&invite.encode()).unwrap(), invite);
        assert_eq!(
            Invite::decode(&invite.encode().replacen("WZB-", "ZB1-", 1)).unwrap(),
            invite
        );
    }

    #[test]
    fn strips_bom_from_peer_urls() {
        assert_eq!(
            parse_peers("\u{feff}tcp://47.122.120.73:11010\r\n"),
            ["tcp://47.122.120.73:11010"]
        );
    }

    #[test]
    fn detects_modern_and_legacy_lan_logs() {
        assert_eq!(
            parse_lan_port("[Render thread/INFO]: Started serving on 37655"),
            Some(37655)
        );
        assert_eq!(
            parse_lan_port("[CHAT] Local game hosted on port 49350"),
            Some(49350)
        );
        assert_eq!(
            parse_lan_port("Starting Minecraft server on *:25565"),
            Some(25565)
        );
    }
}
