use std::{
    collections::VecDeque,
    fs,
    sync::mpsc::{self, Receiver},
    thread,
};

use eframe::egui::{self, Color32, RichText, Stroke};

use crate::{
    core::{self, Invite},
    download::{self, DownloadEvent},
    embedded,
    lan::LanAnnouncer,
    launcher::{self, LauncherInstall},
    metrics::{Monitor, NetworkMetrics, PeerInfo},
};

const PRIMARY: Color32 = Color32::from_rgb(37, 99, 235);
const PRIMARY_DARK: Color32 = Color32::from_rgb(0, 74, 198);
const SURFACE: Color32 = Color32::from_rgb(247, 249, 251);
const SIDEBAR: Color32 = Color32::from_rgb(242, 244, 246);
const CARD: Color32 = Color32::WHITE;
const TEXT: Color32 = Color32::from_rgb(25, 28, 30);
const MUTED: Color32 = Color32::from_rgb(67, 70, 85);
const SUCCESS: Color32 = Color32::from_rgb(5, 150, 105);
const ERROR: Color32 = Color32::from_rgb(186, 26, 26);

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Dashboard,
    Network,
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
enum RoomPage {
    Host,
    Join,
}

#[derive(Clone, Debug, PartialEq)]
enum SessionState {
    Idle,
    Starting,
    Connected,
    Stopping,
    Failed(String),
}

pub struct App {
    section: Section,
    room_page: RoomPage,
    detected_port: Option<u16>,
    manual_host_port: String,
    show_manual_host_port: bool,
    invite_input: String,
    invite_output: String,
    peers: String,
    status: String,
    running: Option<embedded::Runtime>,
    session_state: SessionState,
    lan_announcer: Option<LanAnnouncer>,
    monitor: Option<Monitor>,
    metrics_rx: Option<Receiver<Result<NetworkMetrics, String>>>,
    metrics: NetworkMetrics,
    metrics_error: Option<String>,
    download_history: VecDeque<f64>,
    upload_history: VecDeque<f64>,
    brand_icon: egui::TextureHandle,
    download_rx: Option<Receiver<DownloadEvent>>,
    download_progress: Option<(u64, Option<u64>)>,
    detect_rx: Option<Receiver<Result<(u16, std::path::PathBuf), String>>>,
    creating_room: bool,
    runtime_dir: String,
    server_listeners: String,
    release_url: String,
    launchers: Vec<LauncherInstall>,
    join_port: Option<u16>,
}

impl App {
    pub fn new(context: &eframe::CreationContext<'_>) -> Self {
        configure_style(&context.egui_ctx);
        let brand_icon = context.egui_ctx.load_texture(
            "zbtier-brand",
            egui::ColorImage::from_rgba_unmultiplied(
                [128, 128],
                include_bytes!("../assets/window-icon.rgba"),
            ),
            egui::TextureOptions::LINEAR,
        );
        let peers = fs::read_to_string(core::app_dir().join("peers.txt"))
            .map(|peers| peers.trim_start_matches('\u{feff}').to_owned())
            .map(|peers| {
                if matches!(
                    peers.trim(),
                    "tcp://public.kkrainbow.top:11010" | "tcp://47.122.120.73:1010"
                ) {
                    "tcp://47.122.120.73:11010".into()
                } else {
                    peers
                }
            })
            .unwrap_or_else(|_| "tcp://47.122.120.73:11010".into());
        Self {
            section: Section::Dashboard,
            room_page: RoomPage::Host,
            detected_port: None,
            manual_host_port: String::new(),
            show_manual_host_port: false,
            invite_input: String::new(),
            invite_output: String::new(),
            peers,
            status: "准备就绪".into(),
            running: None,
            session_state: SessionState::Idle,
            lan_announcer: None,
            monitor: None,
            metrics_rx: None,
            metrics: NetworkMetrics::default(),
            metrics_error: None,
            download_history: VecDeque::with_capacity(60),
            upload_history: VecDeque::with_capacity(60),
            brand_icon,
            download_rx: None,
            download_progress: None,
            detect_rx: None,
            creating_room: false,
            runtime_dir: core::app_dir().display().to_string(),
            server_listeners: fs::read_to_string(core::app_dir().join("listeners.txt"))
                .unwrap_or_default(),
            release_url: String::new(),
            launchers: launcher::detect_launchers(),
            join_port: None,
        }
    }

    fn poll(&mut self) {
        if let Some(receiver) = &self.download_rx {
            while let Ok(event) = receiver.try_recv() {
                match event {
                    DownloadEvent::Status(status) => self.status = status,
                    DownloadEvent::Progress { downloaded, total } => {
                        self.download_progress = Some((downloaded, total));
                    }
                    DownloadEvent::Done(path) => {
                        self.status = format!("Release 文件已下载：{}", path.display());
                        self.download_rx = None;
                        break;
                    }
                    DownloadEvent::Error(error) => {
                        self.status = error;
                        self.download_rx = None;
                        break;
                    }
                }
            }
        }

        let detection = self
            .detect_rx
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok());
        if let Some(result) = detection {
            self.detect_rx = None;
            if self.creating_room {
                self.creating_room = false;
                match result {
                    Ok((port, path)) => {
                        self.detected_port = Some(port);
                        self.show_manual_host_port = false;
                        self.status =
                            format!("已从 {} 识别端口 {port}，正在创建房间…", path.display());
                        self.launch_host(port);
                    }
                    Err(error) => {
                        self.detected_port = None;
                        self.invite_output.clear();
                        self.show_manual_host_port = true;
                        self.status = format!("自动识别 LAN 端口失败：{error}");
                    }
                }
            }
        }

        if let Some(receiver) = &self.metrics_rx {
            while let Ok(sample) = receiver.try_recv() {
                match sample {
                    Ok(metrics) => {
                        self.download_history.push_back(metrics.download_rate);
                        self.upload_history.push_back(metrics.upload_rate);
                        while self.download_history.len() > 60 {
                            self.download_history.pop_front();
                        }
                        while self.upload_history.len() > 60 {
                            self.upload_history.pop_front();
                        }
                        self.metrics = metrics;
                        self.metrics_error = None;
                    }
                    Err(error) => self.metrics_error = Some(error),
                }
            }
        }

        if let Some(runtime) = &self.running
            && !runtime.is_running()
        {
            let error = runtime
                .error()
                .unwrap_or_else(|| "EasyTier 实例已停止".into());
            self.status = error.clone();
            self.session_state = SessionState::Failed(error);
            self.lan_announcer = None;
            self.running = None;
            self.monitor = None;
            self.metrics_rx = None;
        }
    }

    fn download(&mut self) {
        if self.download_rx.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        self.download_rx = Some(receiver);
        self.status = "正在准备下载…".into();
        download::download_release(self.release_url.trim().to_owned(), sender);
    }

    fn create_room(&mut self) {
        if self.running.is_some() || self.detect_rx.is_some() {
            return;
        }
        self.creating_room = true;
        self.detected_port = None;
        self.show_manual_host_port = false;
        self.invite_output.clear();
        self.status = "正在自动识别 Minecraft LAN 端口…".into();
        let (sender, receiver) = mpsc::channel();
        self.detect_rx = Some(receiver);
        thread::spawn(move || {
            let _ = sender.send(core::detect_lan_port());
        });
    }

    fn create_room_with_manual_port(&mut self) {
        let port = match self.manual_host_port.trim().parse::<u16>() {
            Ok(port) if port > 0 => port,
            _ => {
                self.status = "手动端口格式错误，请填写 1-65535".into();
                return;
            }
        };
        self.detected_port = Some(port);
        self.show_manual_host_port = false;
        self.status = format!("正在使用手动端口 {port} 创建房间…");
        self.launch_host(port);
    }

    fn launch_host(&mut self, port: u16) {
        self.session_state = SessionState::Starting;
        let result = Invite::new(port).and_then(|invite| {
            let peers = core::parse_peers(&self.peers);
            let listeners = core::parse_peers(&self.server_listeners);
            embedded::Runtime::start_host(&invite, &peers, &listeners)
                .map(|runtime| (invite, runtime))
        });
        match result {
            Ok((invite, runtime)) => {
                self.invite_output = invite.encode();
                let announcement = LanAnnouncer::start_host(port, runtime.handle());
                self.begin_monitor(runtime.handle());
                self.running = Some(runtime);
                self.session_state = SessionState::Connected;
                self.save_peers();
                self.status = match announcement {
                    Ok(announcer) => {
                        self.lan_announcer = Some(announcer);
                        format!("房间已启动，LAN 端口 {port}，请复制邀请码给好友")
                    }
                    Err(error) => format!(
                        "房间已启动，但向玩家发布 LAN 世界失败：{error}；玩家仍可手动连接房主虚拟 IP"
                    ),
                };
            }
            Err(error) => {
                self.invite_output.clear();
                self.session_state = SessionState::Failed(error.clone());
                self.status = format!("创建房间失败：{error}");
            }
        }
    }

    fn start_join(&mut self) {
        if self.running.is_some() {
            return;
        }
        self.session_state = SessionState::Starting;
        let result = Invite::decode(&self.invite_input).and_then(|invite| {
            let peers = core::parse_peers(&self.peers);
            let listeners = core::parse_peers(&self.server_listeners);
            let runtime = embedded::Runtime::start_join(&invite, &peers, &listeners)?;
            let port = runtime
                .local_port()
                .ok_or_else(|| "本地 Minecraft 入口未启动".to_string())?;
            Ok((port, runtime))
        });
        match result {
            Ok((port, runtime)) => {
                self.begin_monitor(runtime.handle());
                self.lan_announcer = None;
                self.join_port = Some(port);
                self.running = Some(runtime);
                self.session_state = SessionState::Connected;
                self.save_peers();
                self.status = format!(
                    "已加入房间，本地地址为 127.0.0.1:{port}；Minecraft 局域网列表将显示房主虚拟 IP"
                );
            }
            Err(error) => {
                self.session_state = SessionState::Failed(error.clone());
                self.status = format!("加入房间失败：{error}");
            }
        }
    }
    fn stop(&mut self) {
        self.session_state = SessionState::Stopping;
        self.lan_announcer = None;
        self.monitor = None;
        self.metrics_rx = None;
        self.running = None;
        self.join_port = None;
        self.session_state = SessionState::Idle;
        self.status = "联机已停止".into();
        self.metrics = NetworkMetrics::default();
        self.metrics_error = None;
        self.download_history.clear();
        self.upload_history.clear();
    }

    fn begin_monitor(&mut self, handle: embedded::InstanceHandle) {
        let (sender, receiver) = mpsc::channel();
        self.monitor = Some(Monitor::start(handle, sender));
        self.metrics_rx = Some(receiver);
    }
    fn save_peers(&self) {
        let peers = core::parse_peers(&self.peers).join("\n");
        let _ = fs::write(core::app_dir().join("peers.txt"), peers);
        let listeners = core::parse_peers(&self.server_listeners).join("\n");
        let _ = fs::write(core::app_dir().join("listeners.txt"), listeners);
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::Image::new(&self.brand_icon)
                    .fit_to_exact_size(egui::vec2(46.0, 46.0))
                    .corner_radius(10),
            );
            ui.vertical(|ui| {
                ui.label(RichText::new("zbtier").size(24.0).strong().color(TEXT));
                ui.label(
                    RichText::new(if self.running.is_some() {
                        "网络运行中"
                    } else {
                        "等待连接"
                    })
                    .size(11.0)
                    .color(if self.running.is_some() {
                        SUCCESS
                    } else {
                        MUTED
                    }),
                );
            });
        });
        ui.add_space(28.0);
        nav_button(
            ui,
            &mut self.section,
            Section::Dashboard,
            '\u{e605}',
            "控制台",
        );
        nav_button(
            ui,
            &mut self.section,
            Section::Network,
            '\u{e76c}',
            "网络状态",
        );
        nav_button(
            ui,
            &mut self.section,
            Section::Settings,
            '\u{e7eb}',
            "高级设置",
        );
        ui.add_space(18.0);
        ui.separator();
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(icon_text('\u{e71d}', 17.0, PRIMARY));
            ui.label(RichText::new("用户列表").size(13.0).strong().color(TEXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(self.metrics.users.len().to_string())
                        .size(11.0)
                        .color(MUTED),
                );
            });
        });
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .id_salt("sidebar-users")
            .max_height(255.0)
            .show(ui, |ui| {
                if self.metrics.users.is_empty() {
                    ui.label(
                        RichText::new(if self.running.is_some() {
                            "正在获取用户信息…"
                        } else {
                            "联机后显示房间用户"
                        })
                        .size(11.0)
                        .color(MUTED),
                    );
                } else {
                    for user in &self.metrics.users {
                        user_item(ui, user);
                    }
                }
            });
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.add_space(14.0);
            ui.label(
                RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                    .size(11.0)
                    .color(MUTED),
            );
            ui.label(
                RichText::new("zbtier 网络引擎")
                    .size(12.0)
                    .strong()
                    .color(PRIMARY_DARK),
            );
        });
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("zbtier").size(32.0).strong().color(TEXT));
        ui.label(
            RichText::new("轻量、自动化的 Minecraft 异地联机工具")
                .size(15.0)
                .color(MUTED),
        );
        ui.label(
            RichText::new("自动识别 LAN 端口，通过 EasyTier 建立房间网络；无需手动配置复杂转发。")
                .size(12.0)
                .color(MUTED),
        );
    }

    fn dashboard(&mut self, ui: &mut egui::Ui, context: &egui::Context) {
        card(ui, |ui| {
            room_tabs(ui, &mut self.room_page);
            ui.add_space(18.0);
            match self.room_page {
                RoomPage::Host => self.host_panel(ui, context),
                RoomPage::Join => self.join_panel(ui),
            }
            ui.add_space(18.0);
            ui.separator();
            ui.add_space(14.0);
            status_row(ui, &self.status, self.running.is_some());
        });

        ui.add_space(20.0);
        ui.columns(4, |columns| {
            metric_card(
                &mut columns[0],
                '\u{e76c}',
                "网络延迟",
                metric_value(self.metrics.latency_ms, "ms"),
                PRIMARY,
            );
            metric_card(
                &mut columns[1],
                '\u{e881}',
                "丢包率",
                metric_value(self.metrics.loss_percent, "%"),
                Color32::from_rgb(84, 79, 192),
            );
            metric_card(
                &mut columns[2],
                '\u{e71d}',
                "下载速度",
                format_rate(self.metrics.download_rate),
                Color32::from_rgb(0, 118, 154),
            );
            metric_card(
                &mut columns[3],
                '\u{e71d}',
                "上传速度",
                format_rate(self.metrics.upload_rate),
                SUCCESS,
            );
        });
    }

    fn host_panel(&mut self, ui: &mut egui::Ui, context: &egui::Context) {
        info_banner(
            ui,
            "请先在单人世界中点击“对局域网开放”，创建房间时会自动读取 LAN 端口。",
        );
        ui.add_space(16.0);
        field_label(ui, "局域网端口");
        egui::Frame::new()
            .fill(Color32::from_rgb(242, 244, 246))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(14, 11))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("LAN").size(13.0).strong().color(PRIMARY));
                    ui.label(
                        RichText::new(match self.detected_port {
                            Some(port) => format!("已自动识别：{port}"),
                            None => "创建时自动识别，无需手动输入".into(),
                        })
                        .color(TEXT),
                    );
                });
            });
        if self.show_manual_host_port && self.running.is_none() {
            ui.add_space(14.0);
            egui::Frame::new()
                .fill(Color32::from_rgb(255, 247, 237))
                .stroke(Stroke::new(1.0, Color32::from_rgb(253, 186, 116)))
                .corner_radius(10)
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    ui.label(RichText::new("未能自动识别 LAN 端口").strong().color(ERROR));
                    ui.label(RichText::new("请查看 Minecraft 聊天栏中的“本地游戏已在端口 XXXXX 上开启”，并填写该端口。").size(11.0).color(MUTED));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        singleline_input(ui, &mut self.manual_host_port, "例如：52493", Some(220.0));
                        if ui.add(egui::Button::new("使用此端口创建").fill(PRIMARY).corner_radius(8)).clicked() {
                            self.create_room_with_manual_port();
                        }
                    });
                });
        }
        ui.add_space(14.0);
        let busy = self.creating_room || self.detect_rx.is_some();
        if self.running.is_none() {
            let label = if busy {
                "正在识别 LAN 端口…"
            } else {
                "自动识别并创建房间"
            };
            if ui.add_enabled(!busy, primary_button(label)).clicked() {
                self.create_room();
            }
        }
        if !self.invite_output.is_empty() {
            ui.add_space(18.0);
            egui::Frame::new()
                .fill(Color32::from_rgb(240, 247, 255))
                .stroke(Stroke::new(1.0, Color32::from_rgb(191, 219, 254)))
                .corner_radius(12)
                .inner_margin(egui::Margin::same(16))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("房间邀请码")
                                    .size(13.0)
                                    .strong()
                                    .color(PRIMARY_DARK),
                            );
                            ui.label(
                                RichText::new(
                                    "发送给好友即可加入，邀请码包含房间密钥，请勿公开分享。",
                                )
                                .size(11.0)
                                .color(MUTED),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new("复制邀请码").corner_radius(8))
                                .clicked()
                            {
                                context.copy_text(self.invite_output.clone());
                                self.status = "邀请码已复制".into();
                            }
                        });
                    });
                    ui.add_space(10.0);
                    egui::Frame::new()
                        .fill(CARD)
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&self.invite_output)
                                        .font(egui::FontId::monospace(14.0))
                                        .color(TEXT),
                                )
                                .wrap()
                                .selectable(true),
                            );
                        });
                });
        }
        if self.running.is_some() {
            ui.add_space(14.0);
            if ui
                .add(icon_action_button('\u{e691}', "停止联机", ERROR, 160.0))
                .clicked()
            {
                self.stop();
            }
        }
    }

    fn join_panel(&mut self, ui: &mut egui::Ui) {
        info_banner(ui, "粘贴房主发送的 WZB 邀请码，端口会从邀请码中自动读取。");
        ui.add_space(16.0);
        field_label(ui, "邀请码");
        let invite_response =
            singleline_input(ui, &mut self.invite_input, "WZB-端口-房间-密钥", None);
        ui.add_space(18.0);
        if self.running.is_none() {
            let submit = invite_response.lost_focus()
                && ui.input(|input| input.key_pressed(egui::Key::Enter));
            if ui
                .add(icon_action_button('', "加入联机房间", PRIMARY_DARK, 230.0))
                .clicked()
                || submit
            {
                self.start_join();
            }
        } else {
            if let Some(port) = self.join_port {
                let address = format!("127.0.0.1:{port}");
                egui::Frame::new()
                    .fill(Color32::from_rgb(236, 253, 245))
                    .stroke(Stroke::new(2.0, Color32::from_rgb(16, 185, 129)))
                    .corner_radius(14)
                    .inner_margin(egui::Margin::same(18))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("MINECRAFT 连接地址")
                                .size(12.0)
                                .strong()
                                .color(SUCCESS),
                        );
                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&address)
                                    .font(egui::FontId::monospace(26.0))
                                    .strong()
                                    .color(TEXT),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new("复制地址")
                                                .fill(SUCCESS)
                                                .corner_radius(8),
                                        )
                                        .clicked()
                                    {
                                        ui.ctx().copy_text(address.clone());
                                    }
                                },
                            );
                        });
                        ui.label(
                            RichText::new("在 Minecraft 多人游戏中添加此服务器地址")
                                .size(11.0)
                                .color(MUTED),
                        );
                    });
            }
            ui.add_space(14.0);
            if ui
                .add(icon_action_button('', "停止联机", ERROR, 160.0))
                .clicked()
            {
                self.stop();
            }
        }
    }

    fn network_page(&mut self, ui: &mut egui::Ui) {
        ui.columns(4, |columns| {
            metric_card(
                &mut columns[0],
                '\u{e76c}',
                "延迟",
                metric_value(self.metrics.latency_ms, "ms"),
                PRIMARY,
            );
            metric_card(
                &mut columns[1],
                '\u{e881}',
                "丢包",
                metric_value(self.metrics.loss_percent, "%"),
                Color32::from_rgb(84, 79, 192),
            );
            metric_card(
                &mut columns[2],
                '\u{e71d}',
                "下行",
                format_rate(self.metrics.download_rate),
                Color32::from_rgb(0, 118, 154),
            );
            metric_card(
                &mut columns[3],
                '\u{e71d}',
                "上行",
                format_rate(self.metrics.upload_rate),
                SUCCESS,
            );
        });
        ui.add_space(18.0);
        card(ui, |ui| {
            ui.label(RichText::new("实时流量").size(22.0).strong().color(TEXT));
            ui.label(
                RichText::new("每 2 秒从内嵌 EasyTier 实例读取一次")
                    .size(12.0)
                    .color(MUTED),
            );
            if let Some(error) = &self.metrics_error {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("监控暂不可用：{error}"))
                            .size(11.0)
                            .color(ERROR),
                    )
                    .wrap(),
                );
            }
            ui.add_space(14.0);
            traffic_chart(ui, &self.download_history, &self.upload_history);
            ui.add_space(14.0);
            ui.columns(3, |columns| {
                key_value(
                    &mut columns[0],
                    "累计下载",
                    &format_bytes(self.metrics.downloaded),
                );
                key_value(
                    &mut columns[1],
                    "累计上传",
                    &format_bytes(self.metrics.uploaded),
                );
                key_value(
                    &mut columns[2],
                    "远端节点",
                    &self.metrics.peer_count.to_string(),
                );
            });
        });
        ui.add_space(18.0);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("用户详情").size(18.0).strong().color(TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("共 {} 个节点", self.metrics.users.len()))
                            .size(11.0)
                            .color(MUTED),
                    );
                });
            });
            ui.add_space(10.0);
            if self.metrics.users.is_empty() {
                ui.label(
                    RichText::new(
                        "联机后将在这里显示主机名、虚拟 IP、延迟、丢包、流量和连接方式。",
                    )
                    .color(MUTED),
                );
            } else {
                egui::ScrollArea::horizontal()
                    .id_salt("peer-table")
                    .show(ui, |ui| {
                        egui::Grid::new("peer-grid")
                            .num_columns(8)
                            .striped(true)
                            .spacing(egui::vec2(18.0, 10.0))
                            .show(ui, |ui| {
                                for title in [
                                    "用户",
                                    "虚拟 IP",
                                    "延迟",
                                    "丢包",
                                    "接收",
                                    "发送",
                                    "连接",
                                    "版本",
                                ] {
                                    ui.label(RichText::new(title).size(11.0).strong().color(MUTED));
                                }
                                ui.end_row();
                                for user in &self.metrics.users {
                                    ui.label(
                                        RichText::new(if user.local {
                                            format!("{}（本机）", user.hostname)
                                        } else {
                                            user.hostname.clone()
                                        })
                                        .strong()
                                        .color(if user.local { PRIMARY_DARK } else { TEXT }),
                                    );
                                    ui.label(&user.ipv4);
                                    ui.label(metric_value(user.latency_ms, "ms"));
                                    ui.label(metric_value(user.loss_percent, "%"));
                                    ui.label(&user.received);
                                    ui.label(&user.sent);
                                    ui.label(&user.connection);
                                    ui.label(&user.version);
                                    ui.end_row();
                                }
                            });
                    });
            }
        });
        ui.add_space(18.0);
        card(ui, |ui| {
            ui.label(RichText::new("运行信息").size(18.0).strong().color(TEXT));
            key_value(
                ui,
                "运行状态",
                if self.running.is_some() {
                    "联机中"
                } else {
                    "未运行"
                },
            );
            key_value(ui, "共享节点", &core::parse_peers(&self.peers).join(", "));
            key_value(ui, "运行目录", &core::app_dir().display().to_string());
        });
        ui.add_space(18.0);
        card(ui, |ui| {
            ui.label(RichText::new("会话诊断").size(18.0).strong().color(TEXT));
            ui.add_space(8.0);
            key_value(ui, "会话状态", &format!("{:?}", self.session_state));
            key_value(
                ui,
                "实例错误",
                &self
                    .running
                    .as_ref()
                    .and_then(|runtime| runtime.error())
                    .unwrap_or_else(|| "无".into()),
            );
            key_value(
                ui,
                "服务器监听",
                &if self.server_listeners.trim().is_empty() {
                    "已关闭".into()
                } else {
                    core::parse_peers(&self.server_listeners).join(", ")
                },
            );
            key_value(
                ui,
                "监控状态",
                self.metrics_error.as_deref().unwrap_or("正常"),
            );
        });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.label(
                RichText::new("内嵌 EasyTier 引擎")
                    .size(22.0)
                    .strong()
                    .color(TEXT),
            );
            ui.add_space(8.0);
            key_value(ui, "集成方式", "Rust 源码内嵌");
            key_value(ui, "EasyTier 版本", easytier::VERSION);
            key_value(
                ui,
                "运行状态",
                if self.running.is_some() {
                    "运行中"
                } else {
                    "未连接"
                },
            );
        });
        ui.add_space(18.0);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Minecraft 启动器")
                        .size(18.0)
                        .strong()
                        .color(TEXT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new("重新检测").corner_radius(8))
                        .clicked()
                    {
                        self.launchers = launcher::detect_launchers();
                        self.status =
                            format!("已检测到 {} 个 Minecraft 启动器", self.launchers.len());
                    }
                });
            });
            ui.add_space(8.0);
            if self.launchers.is_empty() {
                ui.label(
                    RichText::new("未检测到官方启动器、PCL2、HMCL 或 Prism Launcher。")
                        .size(12.0)
                        .color(MUTED),
                );
            } else {
                for install in &self.launchers {
                    ui.group(|ui| {
                        ui.label(RichText::new(install.kind.name()).strong().color(TEXT));
                        ui.label(
                            RichText::new(install.path.display().to_string())
                                .size(11.0)
                                .color(MUTED),
                        );
                        if install.game_dirs.is_empty() {
                            ui.label(RichText::new("未找到实例目录").size(11.0).color(ERROR));
                        } else {
                            for game_dir in &install.game_dirs {
                                ui.label(
                                    RichText::new(format!("实例：{}", game_dir.display()))
                                        .size(11.0)
                                        .color(PRIMARY_DARK),
                                );
                            }
                        }
                    });
                    ui.add_space(6.0);
                }
            }
        });
        ui.add_space(18.0);
        card(ui, |ui| {
            ui.label(
                RichText::new("GitHub Release 下载")
                    .size(18.0)
                    .strong()
                    .color(TEXT),
            );
            ui.label(
                RichText::new(
                    "粘贴具体 Release 文件地址，zbtier 会测速并选择 GitHub 直连或加速通道。",
                )
                .size(12.0)
                .color(MUTED),
            );
            ui.add_space(8.0);
            singleline_input(
                ui,
                &mut self.release_url,
                "https://github.com/owner/repo/releases/download/tag/file.zip",
                None,
            );
            ui.add_space(10.0);
            if ui
                .add_enabled(
                    self.download_rx.is_none(),
                    egui::Button::new("下载 Release 文件")
                        .fill(PRIMARY)
                        .corner_radius(8),
                )
                .clicked()
            {
                self.download();
            }
            if let Some((downloaded, total)) = self.download_progress {
                ui.add_space(10.0);
                let fraction = total
                    .filter(|total| *total > 0)
                    .map(|total| (downloaded as f32 / total as f32).clamp(0.0, 1.0))
                    .unwrap_or(0.0);
                let text = match total {
                    Some(total) => format!(
                        "{} / {}",
                        format_download_bytes(downloaded),
                        format_download_bytes(total)
                    ),
                    None => format!("已下载 {}", format_download_bytes(downloaded)),
                };
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .animate(total.is_none() && self.download_rx.is_some())
                        .text(text)
                        .desired_width(ui.available_width()),
                );
            }
        });
        ui.add_space(18.0);
        card(ui, |ui| {
            ui.label(RichText::new("数据目录").size(18.0).strong().color(TEXT));
            ui.label(
                RichText::new("节点设置、服务器监听配置和下载文件保存在此目录。")
                    .size(12.0)
                    .color(MUTED),
            );
            ui.add_space(10.0);
            ui.add_enabled_ui(self.running.is_none(), |ui| {
                singleline_input(ui, &mut self.runtime_dir, "请输入绝对路径", None);
                ui.add_space(10.0);
                if ui
                    .add(
                        egui::Button::new("保存数据目录")
                            .fill(PRIMARY)
                            .corner_radius(8),
                    )
                    .clicked()
                {
                    let path = std::path::PathBuf::from(self.runtime_dir.trim());
                    match core::set_app_dir(&path) {
                        Ok(()) => {
                            self.runtime_dir = core::app_dir().display().to_string();
                            self.status = "数据目录已保存".into();
                        }
                        Err(error) => self.status = format!("数据目录保存失败：{error}"),
                    }
                }
            });
        });
        ui.add_space(18.0);
        card(ui, |ui| {
            ui.label(RichText::new("共享节点").size(18.0).strong().color(TEXT));
            ui.label(
                RichText::new("用于加入已有 EasyTier 节点，每行一个地址。")
                    .size(12.0)
                    .color(MUTED),
            );
            ui.add_space(8.0);
            multiline_input(ui, &mut self.peers, 4);
            ui.add_space(14.0);
            ui.label(
                RichText::new("EasyTier 服务器监听")
                    .size(18.0)
                    .strong()
                    .color(TEXT),
            );
            ui.label(
                RichText::new("留空表示关闭；填写后本机可作为 EasyTier 节点，例如 tcp://0.0.0.0:11010 和 udp://0.0.0.0:11010。")
                    .size(12.0)
                    .color(MUTED),
            );
            ui.add_space(8.0);
            multiline_input(ui, &mut self.server_listeners, 3);
            ui.add_space(10.0);
            if ui
                .add(
                    egui::Button::new("保存网络设置")
                        .fill(PRIMARY)
                        .corner_radius(8),
                )
                .clicked()
            {
                self.save_peers();
                self.status = "网络设置已保存".into();
            }
        });
    }
}

impl eframe::App for App {
    fn logic(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        context.request_repaint_after(std::time::Duration::from_millis(250));
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let context = root.ctx().clone();
        let available = root.available_size();
        root.set_min_size(available);
        root.painter().rect_filled(root.max_rect(), 0.0, SURFACE);
        root.spacing_mut().item_spacing.x = 0.0;
        root.allocate_ui_with_layout(
            available,
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.set_min_height(available.y);
                egui::Frame::new()
                    .fill(SIDEBAR)
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(188.0);
                        ui.set_min_height(available.y - 32.0);
                        ui.vertical(|ui| self.sidebar(ui));
                    });
                egui::Frame::new()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::same(30))
                    .show(ui, |ui| {
                        ui.set_width((available.x - 252.0).max(540.0));
                        ui.set_min_height(available.y - 60.0);
                        ui.vertical(|ui| {
                            self.header(ui);
                            ui.add_space(26.0);
                            egui::ScrollArea::vertical().show(ui, |ui| match self.section {
                                Section::Dashboard => self.dashboard(ui, &context),
                                Section::Network => self.network_page(ui),
                                Section::Settings => self.settings_page(ui),
                            });
                        });
                    });
            },
        );
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop();
    }
}

fn icon_text(icon: char, size: f32, color: Color32) -> RichText {
    RichText::new(icon.to_string())
        .font(egui::FontId::new(
            size,
            egui::FontFamily::Name("iconfont".into()),
        ))
        .color(color)
}

fn user_item(ui: &mut egui::Ui, user: &PeerInfo) {
    let details = format!(
        "IP: {}\n延迟: {}\n丢包: {}\n接收: {}\n发送: {}\n连接: {}\n版本: {}",
        user.ipv4,
        metric_value(user.latency_ms, "ms"),
        metric_value(user.loss_percent, "%"),
        user.received,
        user.sent,
        user.connection,
        user.version,
    );
    let response = egui::Frame::new()
        .fill(if user.local {
            Color32::from_rgb(230, 240, 255)
        } else {
            CARD
        })
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(icon_text(
                    '\u{e71d}',
                    15.0,
                    if user.local { PRIMARY } else { SUCCESS },
                ));
                ui.vertical(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(if user.local {
                                format!("{}（本机）", user.hostname)
                            } else {
                                user.hostname.clone()
                            })
                            .size(11.0)
                            .strong()
                            .color(TEXT),
                        )
                        .truncate(),
                    );
                    ui.label(RichText::new(&user.ipv4).size(10.0).color(MUTED));
                });
            });
        })
        .response
        .on_hover_text(details);
    response.context_menu(|ui| {
        if ui.button("复制 IP").clicked() {
            ui.ctx().copy_text(user.ipv4.clone());
            ui.close();
        }
    });
    ui.add_space(5.0);
}
fn singleline_input(
    ui: &mut egui::Ui,
    text: &mut String,
    hint: &'static str,
    width: Option<f32>,
) -> egui::Response {
    let width = width.unwrap_or_else(|| ui.available_width());
    let content_width = (width - 28.0).max(40.0);
    egui::Frame::new()
        .fill(Color32::from_rgb(247, 249, 251))
        .stroke(Stroke::new(1.0, Color32::from_rgb(218, 221, 225)))
        .corner_radius(9)
        .inner_margin(egui::Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_width(content_width);
            ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text(hint)
                    .desired_width(content_width)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO),
            )
        })
        .inner
}

fn multiline_input(ui: &mut egui::Ui, text: &mut String, rows: usize) -> egui::Response {
    let width = ui.available_width();
    let content_width = (width - 28.0).max(40.0);
    egui::Frame::new()
        .fill(Color32::from_rgb(247, 249, 251))
        .stroke(Stroke::new(1.0, Color32::from_rgb(218, 221, 225)))
        .corner_radius(9)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(content_width);
            ui.add(
                egui::TextEdit::multiline(text)
                    .desired_rows(rows)
                    .desired_width(content_width)
                    .font(egui::TextStyle::Monospace)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO),
            )
        })
        .inner
}
fn icon_action_button(icon: char, label: &str, fill: Color32, width: f32) -> egui::Button<'_> {
    egui::Button::new((
        icon_text(icon, 18.0, Color32::WHITE),
        RichText::new(label)
            .size(15.0)
            .strong()
            .color(Color32::WHITE),
    ))
    .gap(8.0)
    .fill(fill)
    .corner_radius(9)
    .min_size(egui::vec2(width, 44.0))
}

fn nav_button(ui: &mut egui::Ui, current: &mut Section, target: Section, icon: char, label: &str) {
    let selected = *current == target;
    let color = if selected { Color32::WHITE } else { MUTED };
    let width = ui.available_width();
    let response = egui::Frame::new()
        .fill(if selected {
            PRIMARY
        } else {
            Color32::TRANSPARENT
        })
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(13, 10))
        .show(ui, |ui| {
            ui.set_width((width - 26.0).max(1.0));
            ui.horizontal(|ui| {
                ui.label(icon_text(icon, 19.0, color));
                ui.label(RichText::new(label).size(15.0).strong().color(color));
            });
        })
        .response
        .interact(egui::Sense::click());
    if response.clicked() {
        *current = target;
    }
    ui.add_space(5.0);
}
fn room_tabs(ui: &mut egui::Ui, current: &mut RoomPage) {
    let gap = 4.0;
    let usable = (ui.available_width() - gap).max(2.0);
    let target_ratio = if *current == RoomPage::Host { 0.7 } else { 0.3 };
    let host_ratio =
        ui.ctx()
            .animate_value_with_time(ui.id().with("room-tab-ratio"), target_ratio, 0.26);
    let host_width = usable * host_ratio;
    let join_width = usable - host_width;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        room_tab_button(
            ui,
            current,
            RoomPage::Host,
            '\u{e605}',
            "创建房间",
            host_width,
        );
        room_tab_button(
            ui,
            current,
            RoomPage::Join,
            '\u{e65d}',
            "加入房间",
            join_width,
        );
    });
}

fn room_tab_button(
    ui: &mut egui::Ui,
    current: &mut RoomPage,
    target: RoomPage,
    icon: char,
    label: &str,
    width: f32,
) {
    let selected = *current == target;
    let color = if selected { Color32::WHITE } else { MUTED };
    let response = egui::Frame::new()
        .fill(if selected {
            PRIMARY_DARK
        } else {
            Color32::from_rgb(242, 244, 246)
        })
        .stroke(Stroke::new(
            1.0,
            if selected {
                PRIMARY_DARK
            } else {
                Color32::from_rgb(231, 234, 238)
            },
        ))
        .corner_radius(9)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            let content_width = (width - 28.0).max(1.0);
            ui.set_min_width(content_width);
            ui.set_max_width(content_width);
            ui.horizontal_centered(|ui| {
                ui.label(icon_text(icon, 18.0, color));
                ui.label(RichText::new(label).size(15.0).strong().color(color));
            });
        })
        .response
        .interact(egui::Sense::click());
    if response.clicked() {
        *current = target;
    }
}
fn card(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(195, 198, 215, 75),
        ))
        .corner_radius(16)
        .inner_margin(egui::Margin::same(26))
        .show(ui, contents);
}

fn info_banner(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(Color32::from_rgb(245, 243, 255))
        .stroke(Stroke::new(1.0, Color32::from_rgb(221, 214, 254)))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).color(Color32::from_rgb(79, 70, 229))).wrap(),
            );
        });
}

fn primary_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(
        RichText::new(label)
            .size(15.0)
            .strong()
            .color(Color32::WHITE),
    )
    .fill(PRIMARY_DARK)
    .corner_radius(9)
    .min_size(egui::vec2(230.0, 44.0))
}

fn field_label(ui: &mut egui::Ui, label: &str) {
    ui.label(RichText::new(label).size(12.0).strong().color(MUTED));
}

fn status_row(ui: &mut egui::Ui, status: &str, running: bool) {
    let failed = status.contains("失败") || status.contains("错误") || status.contains("退出");
    let color = if failed {
        ERROR
    } else if running {
        SUCCESS
    } else {
        PRIMARY
    };
    ui.horizontal_top(|ui| {
        ui.label(RichText::new("状态").size(12.0).strong().color(color));
        ui.vertical(|ui| {
            ui.set_max_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(status).strong().color(TEXT)).wrap());
            ui.add(
                egui::Label::new(
                    RichText::new("Windows 发布版会请求管理员权限，以创建 EasyTier 虚拟网卡。")
                        .size(11.0)
                        .color(MUTED),
                )
                .wrap(),
            );
        });
    });
}

fn metric_card(ui: &mut egui::Ui, icon: char, title: &str, value: String, color: Color32) {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(14)
        .inner_margin(egui::Margin::same(18))
        .show(ui, |ui| {
            ui.label(icon_text(icon, 26.0, color));
            ui.add_space(6.0);
            ui.label(RichText::new(title).size(12.0).strong().color(MUTED));
            ui.label(RichText::new(value).size(22.0).strong().color(TEXT));
        });
}

fn format_download_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

fn metric_value(value: Option<f64>, unit: &str) -> String {
    value.map_or_else(|| "--".into(), |value| format!("{value:.1} {unit}"))
}

fn format_rate(bytes: f64) -> String {
    format!("{}/s", format_size(bytes))
}

fn format_bytes(bytes: u64) -> String {
    format_size(bytes as f64)
}

fn format_size(mut bytes: f64) -> String {
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut index = 0;
    while bytes >= 1024.0 && index < units.len() - 1 {
        bytes /= 1024.0;
        index += 1;
    }
    if index == 0 {
        format!("{bytes:.0} {}", units[index])
    } else {
        format!("{bytes:.1} {}", units[index])
    }
}

fn traffic_chart(ui: &mut egui::Ui, download: &VecDeque<f64>, upload: &VecDeque<f64>) {
    let size = egui::vec2(ui.available_width(), 170.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 10.0, Color32::from_rgb(247, 249, 251));
    for step in 1..4 {
        let y = egui::lerp(rect.top()..=rect.bottom(), step as f32 / 4.0);
        ui.painter().line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            Stroke::new(1.0, Color32::from_rgb(230, 232, 234)),
        );
    }
    let max = download
        .iter()
        .chain(upload.iter())
        .copied()
        .fold(1.0_f64, f64::max);
    draw_series(ui, rect, download, max, Color32::from_rgb(0, 118, 154));
    draw_series(ui, rect, upload, max, SUCCESS);
    ui.painter().text(
        rect.left_top() + egui::vec2(10.0, 8.0),
        egui::Align2::LEFT_TOP,
        "下行",
        egui::FontId::proportional(11.0),
        Color32::from_rgb(0, 118, 154),
    );
    ui.painter().text(
        rect.left_top() + egui::vec2(55.0, 8.0),
        egui::Align2::LEFT_TOP,
        "上行",
        egui::FontId::proportional(11.0),
        SUCCESS,
    );
}

fn draw_series(ui: &egui::Ui, rect: egui::Rect, values: &VecDeque<f64>, max: f64, color: Color32) {
    if values.len() < 2 {
        return;
    }
    let points: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = egui::lerp(
                rect.left()..=rect.right(),
                index as f32 / (values.len() - 1) as f32,
            );
            let y = rect.bottom() - ((value / max) as f32 * (rect.height() - 28.0));
            egui::pos2(x, y)
        })
        .collect();
    for pair in points.windows(2) {
        ui.painter()
            .line_segment([pair[0], pair[1]], Stroke::new(2.0, color));
    }
}

fn key_value(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).strong().color(MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).color(TEXT));
        });
    });
    ui.add_space(10.0);
    ui.separator();
    ui.add_space(10.0);
}

fn configure_style(context: &egui::Context) {
    configure_fonts(context);
    context.style_mut_of(egui::Theme::Light, |style| {
        style.visuals.dark_mode = false;
        style.visuals.panel_fill = SURFACE;
        style.visuals.window_fill = CARD;
        style.visuals.extreme_bg_color = Color32::from_rgb(242, 244, 246);
        style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(236, 238, 240);
        style.visuals.widgets.inactive.fg_stroke.color = TEXT;
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(219, 225, 255);
        style.visuals.widgets.active.bg_fill = PRIMARY;
        style.visuals.selection.bg_fill = PRIMARY;
        style.visuals.selection.stroke.color = Color32::WHITE;
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.button_padding = egui::vec2(14.0, 8.0);
        style.spacing.text_edit_width = 320.0;
    });
}

fn configure_fonts(context: &egui::Context) {
    let candidates = [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\simhei.ttf",
        "/System/Library/Fonts/PingFang.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    ];
    let Some(bytes) = candidates.iter().find_map(|path| fs::read(path).ok()) else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert("cjk".into(), egui::FontData::from_owned(bytes).into());
    fonts.font_data.insert(
        "iconfont".into(),
        egui::FontData::from_static(include_bytes!("../font/iconfont.ttf")).into(),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "cjk".into());
    }
    fonts.families.insert(
        egui::FontFamily::Name("iconfont".into()),
        vec!["iconfont".into()],
    );
    context.set_fonts(fonts);
}
