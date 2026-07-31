use std::{
    env,
    fmt::Write as _,
    fs,
    io::{Read, Write},
    net::{Ipv4Addr, TcpStream},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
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
    let mut last_log_port = None;
    for path in logs.into_iter().rev() {
        if let Ok(text) = tail(&path, 4 * 1024 * 1024)
            && let Some(port) = parse_lan_port(&text)
        {
            if minecraft_port_is_live(port) {
                return Ok((port, path));
            }
            last_log_port.get_or_insert((port, path));
        }
    }

    if let Some((port, process_id)) = detect_java_minecraft_port() {
        return Ok((port, PathBuf::from(format!("Java 进程 {process_id}"))));
    }

    Err(
        "未检测到已开放的 Minecraft 局域网世界；请确认世界内已点击“对局域网开放”并保持游戏运行"
            .into(),
    )
}

fn minecraft_port_is_live(port: u16) -> bool {
    minecraft_status_ping(port).is_ok()
        || TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, port).into(),
            Duration::from_millis(350),
        )
        .is_ok()
}

fn minecraft_status_ping(port: u16) -> Result<(), String> {
    let mut stream = TcpStream::connect_timeout(
        &(Ipv4Addr::LOCALHOST, port).into(),
        Duration::from_millis(500),
    )
    .map_err(|error| error.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_millis(700)))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_millis(700)))
        .map_err(|error| error.to_string())?;

    let address = b"127.0.0.1";
    let mut handshake = Vec::new();
    write_varint(&mut handshake, 0);
    write_varint(&mut handshake, -1);
    write_varint(&mut handshake, address.len() as i32);
    handshake.extend_from_slice(address);
    handshake.extend_from_slice(&port.to_be_bytes());
    write_varint(&mut handshake, 1);
    let mut packet = Vec::new();
    write_varint(&mut packet, handshake.len() as i32);
    packet.extend_from_slice(&handshake);
    packet.extend_from_slice(&[1, 0]);
    stream
        .write_all(&packet)
        .map_err(|error| error.to_string())?;

    let length = read_varint(&mut stream)?;
    if !(2..=1024 * 1024).contains(&length) {
        return Err("Minecraft 状态包长度异常".into());
    }
    let packet_id = read_varint(&mut stream)?;
    if packet_id != 0 {
        return Err("端口没有返回 Minecraft 状态包".into());
    }
    let json_length = read_varint(&mut stream)?;
    if json_length <= 0 || json_length > length {
        return Err("Minecraft 状态 JSON 长度异常".into());
    }
    let mut first = [0_u8; 1];
    stream
        .read_exact(&mut first)
        .map_err(|error| error.to_string())?;
    if first[0] != b'{' {
        return Err("端口没有返回 Minecraft 状态 JSON".into());
    }
    Ok(())
}

fn write_varint(output: &mut Vec<u8>, value: i32) {
    let mut value = value as u32;
    loop {
        if value & !0x7f == 0 {
            output.push(value as u8);
            return;
        }
        output.push(((value & 0x7f) | 0x80) as u8);
        value >>= 7;
    }
}

fn read_varint(input: &mut impl Read) -> Result<i32, String> {
    let mut value = 0_u32;
    for offset in 0..5 {
        let mut byte = [0_u8; 1];
        input
            .read_exact(&mut byte)
            .map_err(|error| error.to_string())?;
        value |= ((byte[0] & 0x7f) as u32) << (offset * 7);
        if byte[0] & 0x80 == 0 {
            return Ok(value as i32);
        }
    }
    Err("VarInt 过长".into())
}

#[cfg(windows)]
fn detect_java_minecraft_port() -> Option<(u16, u32)> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let script = r#"
$java = Get-CimInstance Win32_Process | Where-Object {
  $_.Name -in @('java.exe','javaw.exe') -and $_.CommandLine -match '(minecraft|net\.minecraft|forge|fabric|quilt|neoforge)'
} | Select-Object -ExpandProperty ProcessId
if ($java) {
  Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue |
    Where-Object { $_.OwningProcess -in $java -and $_.LocalPort -gt 1024 } |
    ForEach-Object { "{0},{1}" -f $_.LocalPort,$_.OwningProcess }
}
"#;
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x08000000)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let (port, process_id) = line.trim().split_once(',')?;
            Some((port.parse().ok()?, process_id.parse().ok()?))
        })
        .find(|(port, _)| minecraft_status_ping(*port).is_ok())
}

#[cfg(not(windows))]
fn detect_java_minecraft_port() -> Option<(u16, u32)> {
    None
}

fn search_roots() -> Vec<PathBuf> {
    let mut roots = crate::launcher::minecraft_game_dirs();
    if let Ok(path) = env::current_dir() {
        roots.push(path);
    }
    if let Some(home) = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")) {
        roots.push(PathBuf::from(home).join(".minecraft"));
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
    const MARKERS: [&str; 4] = [
        "Local game hosted on port ",
        "Started serving on ",
        "Starting Minecraft server on ",
        "Published LAN server on port ",
    ];
    text.lines().rev().find_map(|line| {
        MARKERS.iter().find_map(|marker| {
            let rest = line.rsplit_once(marker)?.1;
            rest.split(|character: char| !character.is_ascii_digit())
                .filter(|value| !value.is_empty())
                .filter_map(|value| value.parse::<u16>().ok())
                .filter(|port| *port > 0)
                .next_back()
        })
    })
}

pub(crate) fn hostname(role: &str) -> String {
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
        assert_eq!(
            parse_lan_port("[Render thread/INFO]: Published LAN server on port 25565"),
            Some(25565)
        );
    }
}
