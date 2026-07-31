use std::{
    net::{Ipv4Addr, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

pub struct LanAnnouncer {
    stop: Arc<AtomicBool>,
}

impl LanAnnouncer {
    pub fn start(port: u16, motd: String) -> Result<Self, String> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
            .map_err(|error| format!("启动 Minecraft LAN 公告失败：{error}"))?;
        socket
            .set_multicast_ttl_v4(1)
            .map_err(|error| format!("配置 Minecraft LAN 公告失败：{error}"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        thread::spawn(move || {
            let message = format!("[MOTD]{motd}[/MOTD][AD]{port}[/AD]");
            while !worker_stop.load(Ordering::Relaxed) {
                let _ = socket.send_to(message.as_bytes(), (Ipv4Addr::new(224, 0, 2, 60), 4445));
                for _ in 0..15 {
                    if worker_stop.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        });
        Ok(Self { stop })
    }
}

impl Drop for LanAnnouncer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
