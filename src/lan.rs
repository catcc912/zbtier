use std::{
    net::UdpSocket,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use crate::{core::HOST_IP, embedded::InstanceHandle};

pub struct LanAnnouncer {
    stop: Arc<AtomicBool>,
}

impl LanAnnouncer {
    pub fn start_host(port: u16, handle: InstanceHandle) -> Result<Self, String> {
        let socket = bind_host_socket()?;
        socket
            .set_multicast_ttl_v4(1)
            .map_err(|error| format!("配置房主 LAN 公告失败：{error}"))?;
        let message = format!("[MOTD]zbtier 联机世界[/MOTD][AD]{port}[/AD]");
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        thread::spawn(move || {
            while !worker_stop.load(Ordering::Relaxed) {
                let destinations = handle.block_on(async {
                    handle
                        .instance()
                        .route_snapshots()
                        .await
                        .into_iter()
                        .filter_map(|route| {
                            route
                                .ipv4_addr
                                .map(cidr::Ipv4Inet::from)
                                .map(|address| address.address())
                        })
                        .filter(|address| *address != HOST_IP)
                        .collect::<Vec<_>>()
                });
                for address in destinations {
                    let _ = socket.send_to(message.as_bytes(), (address, 4445));
                }
                for _ in 0..10 {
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

fn bind_host_socket() -> Result<UdpSocket, String> {
    for _ in 0..50 {
        if let Ok(socket) = UdpSocket::bind((HOST_IP, 0)) {
            return Ok(socket);
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!("zbtier 房主虚拟 IP {HOST_IP} 尚未就绪"))
}

impl Drop for LanAnnouncer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    #[test]
    fn lan_announcement_uses_the_host_virtual_ip() {
        assert_eq!(HOST_IP, Ipv4Addr::new(10, 114, 114, 1));
    }
}
