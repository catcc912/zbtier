use std::{
    future::Future,
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
};

use easytier::{
    common::config::{
        ConfigLoader, NetworkIdentity, PeerConfig, PortForwardConfig, TomlConfigLoader,
    },
    instance::factory::{NativeCoreInstance, create_native_instance},
};
use easytier_core::instance::CoreInstanceState;
use tokio::runtime::Runtime as TokioRuntime;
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
}

impl Runtime {
    pub fn start_host(
        invite: &Invite,
        peers: &[String],
        server_listeners: &[String],
    ) -> Result<Self, String> {
        start(invite, peers, server_listeners, true, None)
    }

    pub fn start_join(
        invite: &Invite,
        local_port: u16,
        peers: &[String],
        server_listeners: &[String],
    ) -> Result<Self, String> {
        std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, local_port))
            .map_err(|_| format!("本地端口 {local_port} 已被占用"))?;
        start(invite, peers, server_listeners, false, Some(local_port))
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
    local_port: Option<u16>,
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
    flags.private_mode = true;
    flags.no_tun = false;
    config.set_flags(flags);
    config.set_tcp_whitelist(vec![if host {
        invite.port.to_string()
    } else {
        "0".into()
    }]);
    config.set_udp_whitelist(vec![if host {
        invite.port.to_string()
    } else {
        "0".into()
    }]);

    if host {
        config.set_ipv4(Some(
            format!("{HOST_IP}/24")
                .parse()
                .map_err(|error| format!("虚拟 IP 配置错误：{error}"))?,
        ));
    } else {
        config.set_dhcp(true);
    }

    if let Some(local_port) = local_port {
        let bind_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, local_port));
        let dst_addr = SocketAddr::from((HOST_IP, invite.port));
        config.set_port_forwards(vec![
            PortForwardConfig {
                bind_addr,
                dst_addr,
                proto: "tcp".into(),
            },
            PortForwardConfig {
                bind_addr,
                dst_addr,
                proto: "udp".into(),
            },
        ]);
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
    Ok(Runtime { tokio, instance })
}

fn parse_urls(values: &[String]) -> Result<Vec<Url>, String> {
    values
        .iter()
        .map(|value| {
            Url::parse(value).map_err(|error| format!("EasyTier 地址 {value} 无效：{error}"))
        })
        .collect()
}
