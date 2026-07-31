use std::{
    future::Future,
    net::{Ipv4Addr, SocketAddr, TcpListener},
    sync::Arc,
    time::Duration,
};

use easytier::{
    common::config::{ConfigLoader, NetworkIdentity, PeerConfig, TomlConfigLoader},
    instance::factory::{NativeCoreInstance, create_native_instance},
};
use easytier_core::instance::CoreInstanceState;
use tokio::{
    io::copy_bidirectional, net::TcpStream, runtime::Runtime as TokioRuntime, task::JoinHandle,
};
use url::Url;

use crate::core::{HOST_IP, Invite};

#[derive(Clone)]
pub struct InstanceHandle {
    tokio: Arc<TokioRuntime>,
    instance: Arc<NativeCoreInstance>,
}

impl InstanceHandle {
    pub fn instance(&self) -> Arc<NativeCoreInstance> {
        self.instance.clone()
    }

    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.tokio.block_on(future)
    }
}

pub struct Runtime {
    tokio: Arc<TokioRuntime>,
    instance: Arc<NativeCoreInstance>,
    forward_task: Option<JoinHandle<()>>,
    local_port: Option<u16>,
}

impl Runtime {
    pub fn start_host(
        invite: &Invite,
        peers: &[String],
        server_listeners: &[String],
    ) -> Result<Self, String> {
        start(invite, peers, server_listeners, true)
    }

    pub fn start_join(
        invite: &Invite,
        peers: &[String],
        server_listeners: &[String],
    ) -> Result<Self, String> {
        let mut runtime = start(invite, peers, server_listeners, false)?;
        if let Err(error) = runtime.start_tcp_forward(invite.port) {
            runtime.stop();
            return Err(error);
        }
        Ok(runtime)
    }

    fn start_tcp_forward(&mut self, host_port: u16) -> Result<(), String> {
        let (listener, local_port) = bind_available_local_port(host_port)?;
        listener
            .set_nonblocking(true)
            .map_err(|error| format!("配置本地 Minecraft 入口失败：{error}"))?;

        let _guard = self.tokio.enter();
        let listener = tokio::net::TcpListener::from_std(listener)
            .map_err(|error| format!("启动本地 Minecraft 入口失败：{error}"))?;
        let destination = SocketAddr::from((HOST_IP, host_port));
        self.forward_task = Some(self.tokio.spawn(async move {
            loop {
                let Ok((mut incoming, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let Some(mut outgoing) = connect_host(destination).await else {
                        return;
                    };
                    let _ = copy_bidirectional(&mut incoming, &mut outgoing).await;
                });
            }
        }));
        self.local_port = Some(local_port);
        Ok(())
    }
    pub fn local_port(&self) -> Option<u16> {
        self.local_port
    }

    pub fn handle(&self) -> InstanceHandle {
        InstanceHandle {
            tokio: self.tokio.clone(),
            instance: self.instance.clone(),
        }
    }

    pub fn is_running(&self) -> bool {
        self.instance.state() == CoreInstanceState::Running
    }

    pub fn error(&self) -> Option<String> {
        self.instance.latest_error()
    }

    pub fn stop(&self) {
        if let Some(task) = &self.forward_task {
            task.abort();
        }
        self.tokio.block_on(self.instance.stop());
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop();
    }
}

fn start(
    invite: &Invite,
    peers: &[String],
    server_listeners: &[String],
    host: bool,
) -> Result<Runtime, String> {
    if peers.is_empty() && server_listeners.is_empty() {
        return Err("请至少填写一个共享节点或启用 EasyTier 服务器监听".into());
    }

    let config = TomlConfigLoader::default();
    config.set_inst_name("zbtier".into());
    config.set_hostname(Some(crate::core::hostname(if host {
        "host"
    } else {
        "player"
    })));
    config.set_network_identity(NetworkIdentity::new(
        format!("zbtier-{}", invite.room),
        invite.secret.clone(),
    ));
    config.set_peers(
        parse_urls(peers)?
            .into_iter()
            .map(|uri| PeerConfig {
                uri,
                peer_public_key: None,
            })
            .collect(),
    );
    config.set_listeners(parse_urls(server_listeners)?);

    let mut flags = config.get_flags();
    flags.dev_name = "zbtier".into();
    flags.private_mode = true;
    flags.no_tun = false;
    config.set_flags(flags);
    config.set_tcp_whitelist(vec![if host {
        invite.port.to_string()
    } else {
        "0".into()
    }]);
    config.set_udp_whitelist(if host {
        vec![invite.port.to_string()]
    } else {
        vec!["0".into(), "4445".into()]
    });

    if host {
        config.set_ipv4(Some(
            format!("{HOST_IP}/24")
                .parse()
                .map_err(|error| format!("虚拟 IP 配置错误：{error}"))?,
        ));
    } else {
        config.set_dhcp(true);
    }

    let tokio = Arc::new(
        TokioRuntime::new().map_err(|error| format!("创建 EasyTier 运行时失败：{error}"))?,
    );
    let _guard = tokio.enter();
    let instance = create_native_instance(config)
        .map_err(|error| format!("创建 EasyTier 实例失败：{error:#}"))?;
    tokio
        .block_on(instance.start())
        .map_err(|error| format!("启动 EasyTier 失败：{error:#}"))?;
    Ok(Runtime {
        tokio,
        instance,
        forward_task: None,
        local_port: None,
    })
}

fn bind_available_local_port(start_port: u16) -> Result<(TcpListener, u16), String> {
    for port in start_port..=u16::MAX {
        if let Ok(listener) = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)) {
            return Ok((listener, port));
        }
    }
    Err(format!(
        "从房主端口 {start_port} 开始未找到可用的本地 Minecraft 端口"
    ))
}

async fn connect_host(destination: SocketAddr) -> Option<TcpStream> {
    for _ in 0..50 {
        if let Ok(stream) = TcpStream::connect(destination).await {
            return Some(stream);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    None
}

fn parse_urls(values: &[String]) -> Result<Vec<Url>, String> {
    values
        .iter()
        .map(|value| {
            Url::parse(value).map_err(|error| format!("EasyTier 地址 {value} 无效：{error}"))
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_entry_uses_the_requested_port_or_the_next_available_one() {
        let temporary = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = temporary.local_addr().unwrap().port();
        drop(temporary);
        let (_listener, selected) = bind_available_local_port(port).unwrap();
        assert!(selected >= port);
    }
    #[test]
    fn player_entry_increments_an_occupied_host_port() {
        let occupied = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = occupied.local_addr().unwrap().port();
        if port < u16::MAX {
            let (_listener, selected) = bind_available_local_port(port).unwrap();
            assert!(selected > port);
        }
    }
}
