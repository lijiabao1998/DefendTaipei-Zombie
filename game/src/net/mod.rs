//! Unified LAN Listen-Server and VPS Dedicated-Server multiplayer module.
//!
//! Uses a single authoritative Client–Server UDP protocol across both local Wi-Fi
//! / hotspot sessions (default max 8 players) and headless VPS deployments
//! (configurable up to 16 players), with per-room toggleable player interaction
//! rules ([`RoomRules`]).

pub mod protocol;
pub mod session;
pub mod survivors;
pub mod transport;

use std::collections::{BTreeSet, HashMap};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Instant;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::audio::{GunKind, SfxEvent};
use crate::combat::tuning::GunFam;
use crate::combat::{GameState, Gunshot, HitCause, PlayerHit, PlayerStance};
use crate::game_flow::GameFlow;
use crate::human::RigAnim;
use crate::inventory::Inventory;
use crate::map::Obstacles;
use crate::outbreak::OutbreakState;
use crate::player::Player;
use crate::roles::{Gender, SelectedRole};
use crate::worldplay::ScavengeState;

use self::protocol::{
    AnimCode, DEFAULT_DISCOVERY_PORT, DEFAULT_GAME_PORT, DEFAULT_LAN_MAX_PLAYERS, GunFamCode,
    PeerId, PlayerAppearance, PlayerPose, RoomRules, RuleToggle, sanitize_label,
};
use self::session::{ClientConnState, ClientEvent, ClientSession, HostEvent, HostSession};
use self::survivors::{ActiveSurvivors, refresh_active_survivors, sync_remote_players};
use self::transport::{DiscoveredRoom, LanBrowser};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NetMode {
    #[default]
    Offline,
    Host,
    Client,
}

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct NetConfig {
    pub initial_mode: NetMode,
    pub bind_port: u16,
    pub connect_addr: Option<SocketAddr>,
    pub room_name: String,
    pub player_name: String,
    pub rules: RoomRules,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            initial_mode: NetMode::Offline,
            bind_port: DEFAULT_GAME_PORT,
            connect_addr: None,
            room_name: "Wanhua Co-op".to_owned(),
            player_name: "Survivor".to_owned(),
            rules: RoomRules::default(),
        }
    }
}

impl NetConfig {
    #[cfg(not(target_os = "android"))]
    pub fn from_env() -> Self {
        let args: Vec<String> = std::env::args().skip(1).collect();
        Self::parse_args(args)
    }

    #[cfg(target_os = "android")]
    pub fn from_env() -> Self {
        Self::default()
    }

    pub fn parse_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let items: Vec<String> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
        if items
            .iter()
            .any(|a| matches!(a.as_str(), "--qa" | "--model-qa" | "--audio-qa"))
        {
            return Self::default();
        }
        let mut cfg = Self::default();
        let mut i = 0;
        while i < items.len() {
            match items[i].as_str() {
                "--host" => {
                    cfg.initial_mode = NetMode::Host;
                    if let Some(next) = items.get(i + 1)
                        && !next.starts_with('-')
                        && let Ok(port) = next.parse::<u16>()
                        && port > 0
                    {
                        cfg.bind_port = port;
                        i += 1;
                    }
                }
                "--join" => {
                    if let Some(raw) = items.get(i + 1) {
                        if let Some(addr) = parse_server_addr(raw) {
                            cfg.initial_mode = NetMode::Client;
                            cfg.connect_addr = Some(addr);
                        }
                        i += 1;
                    }
                }
                "--max-players" => {
                    if let Some(raw) = items.get(i + 1) {
                        if let Ok(cap) = raw.parse::<u8>() {
                            cfg.rules.apply_toggle(RuleToggle::MaxPlayers(cap));
                        }
                        i += 1;
                    }
                }
                "--friendly-fire" => cfg.rules.apply_toggle(RuleToggle::FriendlyFire(true)),
                "--pvp-loot-drop" => cfg.rules.apply_toggle(RuleToggle::PvpLootDrop(true)),
                "--room" => {
                    if let Some(raw) = items.get(i + 1) {
                        cfg.room_name = sanitize_label(raw, 32, "Wanhua Co-op");
                        i += 1;
                    }
                }
                "--name" => {
                    if let Some(raw) = items.get(i + 1) {
                        cfg.player_name = sanitize_label(raw, 24, "Survivor");
                        i += 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        cfg.rules = cfg.rules.sanitized();
        cfg
    }
}

fn parse_server_addr(raw: &str) -> Option<SocketAddr> {
    if let Ok(addr) = raw.parse::<SocketAddr>() {
        return Some(addr);
    }
    format!("{raw}:{DEFAULT_GAME_PORT}").parse().ok()
}

#[derive(Message, Clone, Debug)]
pub enum NetControl {
    StartHost {
        bind_port: u16,
        room_name: String,
        player_name: String,
        rules: RoomRules,
    },
    JoinServer {
        addr: SocketAddr,
        player_name: String,
    },
    SetRule(RuleToggle),
    BrowseLan(bool),
    Disconnect,
}

#[derive(Resource, Clone, Debug)]
pub struct NetStatus {
    pub mode: NetMode,
    pub local_peer: Option<PeerId>,
    pub connected_players: usize,
    pub rules: RoomRules,
    pub room_name: String,
    pub status_line: String,
    pub discovered_rooms: Vec<DiscoveredRoom>,
}

impl Default for NetStatus {
    fn default() -> Self {
        Self {
            mode: NetMode::Offline,
            local_peer: None,
            connected_players: 1,
            rules: RoomRules {
                max_players: DEFAULT_LAN_MAX_PLAYERS,
                ..RoomRules::default()
            },
            room_name: String::new(),
            status_line: "Offline".to_owned(),
            discovered_rooms: Vec::new(),
        }
    }
}

pub enum ActiveSession {
    Offline,
    Host(HostSession),
    Client(ClientSession),
}

#[derive(Resource)]
pub struct NetRuntime {
    pub session: ActiveSession,
    pub player_name: String,
    pub host_shot_times: HashMap<PeerId, f64>,
    pub auto_started: bool,
    pub browser: Option<LanBrowser>,
}

impl Default for NetRuntime {
    fn default() -> Self {
        Self {
            session: ActiveSession::Offline,
            player_name: "Survivor".to_owned(),
            host_shot_times: HashMap::new(),
            auto_started: false,
            browser: None,
        }
    }
}

impl NetRuntime {
    pub fn local_peer(&self) -> Option<PeerId> {
        match &self.session {
            ActiveSession::Offline => None,
            ActiveSession::Host(_) => Some(PeerId::HOST),
            ActiveSession::Client(c) => c.local_peer(),
        }
    }

    pub fn rules(&self) -> RoomRules {
        match &self.session {
            ActiveSession::Offline => RoomRules::default(),
            ActiveSession::Host(h) => h.rules(),
            ActiveSession::Client(c) => c.rules(),
        }
    }

    pub fn remote_snapshots(
        &self,
        now: Instant,
    ) -> Vec<(PeerId, PlayerAppearance, PlayerPose, Option<f64>)> {
        match &self.session {
            ActiveSession::Offline => Vec::new(),
            ActiveSession::Host(h) => h
                .peers()
                .values()
                .map(|p| {
                    (
                        p.peer,
                        p.appearance.clone(),
                        p.pose,
                        self.host_shot_times.get(&p.peer).copied(),
                    )
                })
                .collect(),
            ActiveSession::Client(c) => c
                .peers()
                .values()
                .map(|p| {
                    (
                        p.peer,
                        p.appearance.clone(),
                        p.sample_pose(now),
                        p.last_shot_at,
                    )
                })
                .collect(),
        }
    }

    pub fn start_host(
        &mut self,
        bind_port: u16,
        room_name: String,
        player_name: String,
        rules: RoomRules,
    ) -> Result<(), String> {
        self.stop();
        self.player_name = sanitize_label(&player_name, 24, "Survivor");
        let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, bind_port));
        let discovery_target = SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::BROADCAST,
            DEFAULT_DISCOVERY_PORT,
        ));
        let host = HostSession::start(bind_addr, Some(discovery_target), room_name, rules)
            .map_err(|e| format!("Failed to bind host UDP socket: {e}"))?;
        if let Ok(local) = host.local_addr() {
            println!(
                "DTNET host listening={local} max_players={} friendly_fire={}",
                host.rules().max_players,
                host.rules().friendly_fire
            );
        }
        self.session = ActiveSession::Host(host);
        Ok(())
    }

    pub fn start_client(&mut self, addr: SocketAddr, player_name: String) -> Result<(), String> {
        self.stop();
        self.player_name = sanitize_label(&player_name, 24, "Survivor");
        let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
        let appearance = PlayerAppearance {
            name: self.player_name.clone(),
            ..PlayerAppearance::default()
        };
        let client = ClientSession::connect(bind_addr, addr, appearance, Instant::now())
            .map_err(|e| format!("Failed to start UDP client: {e}"))?;
        println!("DTNET client connecting={addr}");
        self.session = ActiveSession::Client(client);
        Ok(())
    }

    pub fn stop(&mut self) {
        let now = Instant::now();
        match &mut self.session {
            ActiveSession::Offline => {}
            ActiveSession::Host(h) => h.shutdown(now),
            ActiveSession::Client(c) => c.disconnect(now),
        }
        self.session = ActiveSession::Offline;
        self.host_shot_times.clear();
    }
}

#[derive(Resource, Default)]
struct DoorSyncCache {
    seeded: bool,
    closed: BTreeSet<u32>,
    barricaded: BTreeSet<u32>,
}

pub struct NetPlugin;

impl Plugin for NetPlugin {
    fn build(&self, app: &mut App) {
        let config = NetConfig::from_env();
        let runtime = NetRuntime {
            player_name: config.player_name.clone(),
            ..NetRuntime::default()
        };
        app.insert_resource(config)
            .insert_resource(runtime)
            .init_resource::<NetStatus>()
            .init_resource::<ActiveSurvivors>()
            .init_resource::<DoorSyncCache>()
            .add_message::<NetControl>()
            .add_systems(OnEnter(GameFlow::Playing), auto_start_from_config)
            .add_systems(OnEnter(GameFlow::Title), reset_on_title)
            .add_systems(
                Update,
                (
                    handle_net_control,
                    pump_network,
                    sync_remote_players,
                    refresh_active_survivors,
                )
                    .chain()
                    .after(crate::worldplay::WorldSet)
                    .run_if(crate::boot::done),
            );
    }
}

fn auto_start_from_config(config: Res<NetConfig>, mut runtime: ResMut<NetRuntime>) {
    if runtime.auto_started || config.initial_mode == NetMode::Offline {
        return;
    }
    runtime.auto_started = true;
    match config.initial_mode {
        NetMode::Offline => {}
        NetMode::Host => {
            if let Err(err) = runtime.start_host(
                config.bind_port,
                config.room_name.clone(),
                config.player_name.clone(),
                config.rules,
            ) {
                println!("DTNET error={err}");
            }
        }
        NetMode::Client => {
            if let Some(addr) = config.connect_addr
                && let Err(err) = runtime.start_client(addr, config.player_name.clone())
            {
                println!("DTNET error={err}");
            }
        }
    }
}

fn reset_on_title(mut runtime: ResMut<NetRuntime>, mut cache: ResMut<DoorSyncCache>) {
    runtime.stop();
    runtime.auto_started = false;
    *cache = DoorSyncCache::default();
}

fn handle_net_control(
    mut commands: MessageReader<NetControl>,
    mut runtime: ResMut<NetRuntime>,
    mut status: ResMut<NetStatus>,
    mut cache: ResMut<DoorSyncCache>,
) {
    let now = Instant::now();
    for cmd in commands.read() {
        match cmd {
            NetControl::StartHost {
                bind_port,
                room_name,
                player_name,
                rules,
            } => {
                *cache = DoorSyncCache::default();
                match runtime.start_host(*bind_port, room_name.clone(), player_name.clone(), *rules)
                {
                    Ok(()) => status.status_line = format!("Hosting on UDP port {bind_port}"),
                    Err(e) => status.status_line = e,
                }
            }
            NetControl::JoinServer { addr, player_name } => {
                *cache = DoorSyncCache::default();
                match runtime.start_client(*addr, player_name.clone()) {
                    Ok(()) => status.status_line = format!("Connecting to {addr}"),
                    Err(e) => status.status_line = e,
                }
            }
            NetControl::SetRule(toggle) => {
                if let ActiveSession::Host(host) = &mut runtime.session {
                    status.rules = host.set_rule(*toggle, now);
                }
            }
            NetControl::BrowseLan(enable) => {
                if *enable {
                    if runtime.browser.is_none() {
                        let bind_addr = SocketAddr::V4(SocketAddrV4::new(
                            Ipv4Addr::UNSPECIFIED,
                            DEFAULT_DISCOVERY_PORT,
                        ));
                        runtime.browser = LanBrowser::bind(bind_addr).ok();
                    }
                } else {
                    runtime.browser = None;
                    status.discovered_rooms.clear();
                }
            }
            NetControl::Disconnect => {
                runtime.stop();
                *cache = DoorSyncCache::default();
                status.mode = NetMode::Offline;
                status.local_peer = None;
                status.connected_players = 1;
                status.status_line = "Offline".to_owned();
            }
        }
    }
}

#[derive(SystemParam)]
struct LocalPlayerRead<'w, 's> {
    local: Query<'w, 's, (&'static Transform, Option<&'static RigAnim>), With<Player>>,
    stance: Option<Res<'w, PlayerStance>>,
    role: Option<Res<'w, SelectedRole>>,
    inventory: Option<Res<'w, Inventory>>,
    outbreak: Option<Res<'w, OutbreakState>>,
}

#[derive(SystemParam)]
struct GameplaySyncIo<'w, 's> {
    obstacles: Option<Res<'w, Obstacles>>,
    scavenge: Option<ResMut<'w, ScavengeState>>,
    game: Option<ResMut<'w, GameState>>,
    shots: MessageReader<'w, 's, Gunshot>,
    sfx: MessageWriter<'w, SfxEvent>,
    hits: MessageWriter<'w, PlayerHit>,
}

fn gun_kind_from_code(fam: GunFamCode) -> GunKind {
    match GunFam::from(fam) {
        GunFam::Pistol => GunKind::Pistol,
        GunFam::Rifle | GunFam::Bullpup => GunKind::Rifle,
        GunFam::Dmr | GunFam::Sniper => GunKind::Sniper,
        GunFam::Lmg | GunFam::Smg => GunKind::Mg,
        GunFam::Shotgun => GunKind::Shotgun,
        GunFam::Launcher => GunKind::At,
    }
}

fn gather_local_appearance(
    player_name: &str,
    role: Option<&SelectedRole>,
    inventory: Option<&Inventory>,
) -> PlayerAppearance {
    let sel = role.copied().unwrap_or_default();
    let (gun, helmet, vest) = if let Some(bag) = inventory {
        let g = crate::inventory::item(&bag.equipped)
            .filter(|d| d.kind.is_weapon() && bag.count(d.id) > 0)
            .map_or("", |d| d.id);
        let h = crate::inventory::item(&bag.helmet)
            .filter(|d| {
                d.armor_slot == Some(crate::inventory::ArmorSlot::Helmet) && bag.count(d.id) > 0
            })
            .map_or("", |d| d.id);
        let v = crate::inventory::item(&bag.vest)
            .filter(|d| {
                d.armor_slot == Some(crate::inventory::ArmorSlot::Vest) && bag.count(d.id) > 0
            })
            .map_or("", |d| d.id);
        (g, h, v)
    } else {
        ("", "", "")
    };
    PlayerAppearance {
        name: sanitize_label(player_name, 24, "Survivor"),
        role_id: sel.role().id.to_owned(),
        female: sel.gender == Gender::Female,
        gun: gun.to_owned(),
        helmet: helmet.to_owned(),
        vest: vest.to_owned(),
    }
}

fn gather_local_pose(
    local: &Query<(&Transform, Option<&RigAnim>), With<Player>>,
    stance: Option<&PlayerStance>,
    game: Option<&GameState>,
    outbreak: Option<&OutbreakState>,
) -> PlayerPose {
    let Ok((tf, rig_anim)) = local.single() else {
        return PlayerPose::default();
    };
    let forward = tf.forward();
    let yaw = forward.x.atan2(forward.z);
    PlayerPose {
        pos: [tf.translation.x, tf.translation.z],
        yaw,
        speed: rig_anim.map_or(0.0, |r| r.speed),
        anim: rig_anim.map_or(AnimCode::Idle, |r| AnimCode::from(r.state)),
        hp: game.map_or(100.0, |g| g.hp),
        infection: outbreak.map_or(0.0, |o| o.infection),
        sneaking: stance.is_some_and(|s| s.sneak || s.low_cover),
    }
}

fn pump_network(
    time: Res<Time>,
    flow: Res<State<GameFlow>>,
    local: LocalPlayerRead,
    mut io: GameplaySyncIo,
    mut runtime: ResMut<NetRuntime>,
    mut status: ResMut<NetStatus>,
    mut door_cache: ResMut<DoorSyncCache>,
) {
    let now = Instant::now();
    let sim_time = time.elapsed_secs_f64();

    if flow.get() == &GameFlow::Title {
        if let Some(browser) = &mut runtime.browser {
            status.discovered_rooms = browser.poll(now);
        }
    } else if runtime.browser.is_some() {
        runtime.browser = None;
    }

    if matches!(runtime.session, ActiveSession::Offline) {
        status.mode = NetMode::Offline;
        status.local_peer = None;
        status.connected_players = 1;
        return;
    }

    let appearance = gather_local_appearance(
        &runtime.player_name,
        local.role.as_deref(),
        local.inventory.as_deref(),
    );
    let pose = gather_local_pose(
        &local.local,
        local.stance.as_deref(),
        io.game.as_deref(),
        local.outbreak.as_deref(),
    );
    let local_shots: Vec<([f32; 3], GunFamCode)> = io
        .shots
        .read()
        .filter(|s| s.by_player)
        .map(|s| (s.pos.to_array(), GunFamCode::from(s.fam)))
        .collect();

    let (closed_now, bar_now): (Vec<u32>, Vec<u32>) = io.obstacles.as_deref().map_or_else(
        || (Vec::new(), Vec::new()),
        |obs| (obs.doors().closed_ids(), obs.doors().barricaded_ids()),
    );
    let closed_set: BTreeSet<u32> = closed_now.iter().copied().collect();
    let bar_set: BTreeSet<u32> = bar_now.iter().copied().collect();
    let mut local_door_deltas = Vec::new();
    if io.obstacles.is_some() {
        if !door_cache.seeded {
            door_cache.seeded = true;
            door_cache.closed = closed_set.clone();
            door_cache.barricaded = bar_set.clone();
        } else {
            let changed: BTreeSet<u32> = door_cache
                .closed
                .symmetric_difference(&closed_set)
                .chain(door_cache.barricaded.symmetric_difference(&bar_set))
                .copied()
                .collect();
            for id in changed {
                local_door_deltas.push((id, !closed_set.contains(&id), bar_set.contains(&id)));
            }
            door_cache.closed = closed_set;
            door_cache.barricaded = bar_set;
        }
    }

    let mut apply_damage: Option<(f32, bool)> = None;
    let mut remote_shots_sfx: Vec<(Vec3, GunKind)> = Vec::new();
    let mut synced_doors_changed = false;

    let rt = &mut *runtime;
    let session_ptr = &mut rt.session;
    let shot_times = &mut rt.host_shot_times;
    match session_ptr {
        ActiveSession::Offline => {}
        ActiveSession::Host(host) => {
            for (origin, fam) in local_shots {
                host.broadcast_host_shot(origin, fam, now);
            }
            for (id, open, barricaded) in local_door_deltas {
                host.broadcast_door_change(id, open, barricaded, now);
            }
            let events = host.tick(now, &appearance, pose, &closed_now, &bar_now);
            for ev in events {
                match ev {
                    HostEvent::PeerJoined(p) => {
                        println!("DTNET host_peer_joined peer={}", p.peer.0);
                    }
                    HostEvent::PeerLeft { peer, .. } => {
                        shot_times.remove(&peer);
                    }
                    HostEvent::DoorRequested {
                        building_id,
                        open,
                        barricaded,
                        ..
                    } => {
                        if let Some(obs) = io.obstacles.as_deref() {
                            obs.doors().set_barricaded(building_id, barricaded);
                            obs.doors().set_open(building_id, open);
                            let actual_open = obs.doors().is_open(building_id);
                            let actual_bar = obs.doors().is_barricaded(building_id);
                            if actual_open {
                                door_cache.closed.remove(&building_id);
                            } else {
                                door_cache.closed.insert(building_id);
                            }
                            if actual_bar {
                                door_cache.barricaded.insert(building_id);
                            } else {
                                door_cache.barricaded.remove(&building_id);
                            }
                            synced_doors_changed = true;
                            host.broadcast_door_change(building_id, actual_open, actual_bar, now);
                        }
                    }
                    HostEvent::RemoteShot { peer, origin, fam } => {
                        shot_times.insert(peer, sim_time);
                        remote_shots_sfx.push((Vec3::from_array(origin), gun_kind_from_code(fam)));
                    }
                    HostEvent::LocalDamage { dmg, bleed, .. } => {
                        apply_damage = Some((dmg, bleed));
                    }
                }
            }
            status.mode = NetMode::Host;
            status.local_peer = Some(PeerId::HOST);
            status.connected_players = host.total_players();
            status.rules = host.rules();
            status.room_name = host.room_name().to_owned();
            status.status_line = format!(
                "Host ({}/{}) · FF:{}",
                host.total_players(),
                host.rules().max_players,
                if host.rules().friendly_fire {
                    "ON"
                } else {
                    "OFF"
                }
            );
        }
        ActiveSession::Client(client) => {
            for (origin, fam) in local_shots {
                client.send_fire_shot(origin, fam, now);
            }
            for (id, open, barricaded) in local_door_deltas {
                client.send_door_request(id, open, barricaded, now);
            }
            let events = client.tick(now, sim_time, &appearance, pose);
            for ev in events {
                match ev {
                    ClientEvent::Connected {
                        assigned_peer,
                        room_name,
                        rules,
                    } => {
                        println!(
                            "DTNET connected peer={} room=\"{}\" max_players={}",
                            assigned_peer.0, room_name, rules.max_players
                        );
                    }
                    ClientEvent::Rejected(reason) => {
                        status.status_line = format!("Rejected: {reason:?}");
                    }
                    ClientEvent::PeerJoined(peer) => {
                        println!("DTNET remote_joined peer={}", peer.0);
                    }
                    ClientEvent::PeerLeft { .. } | ClientEvent::RulesUpdated(_) => {}
                    ClientEvent::DoorSnapshot { closed, barricaded } => {
                        if let Some(obs) = io.obstacles.as_deref() {
                            obs.doors().replace_state(&closed, &barricaded);
                            door_cache.seeded = true;
                            door_cache.closed = obs.doors().closed_ids().into_iter().collect();
                            door_cache.barricaded =
                                obs.doors().barricaded_ids().into_iter().collect();
                            synced_doors_changed = true;
                        }
                    }
                    ClientEvent::DoorChanged {
                        building_id,
                        open,
                        barricaded,
                    } => {
                        if let Some(obs) = io.obstacles.as_deref() {
                            obs.doors().set_barricaded(building_id, barricaded);
                            obs.doors().set_open(building_id, open);
                            if obs.doors().is_open(building_id) {
                                door_cache.closed.remove(&building_id);
                            } else {
                                door_cache.closed.insert(building_id);
                            }
                            if obs.doors().is_barricaded(building_id) {
                                door_cache.barricaded.insert(building_id);
                            } else {
                                door_cache.barricaded.remove(&building_id);
                            }
                            synced_doors_changed = true;
                        }
                    }
                    ClientEvent::RemoteShot { origin, fam, .. } => {
                        remote_shots_sfx.push((Vec3::from_array(origin), gun_kind_from_code(fam)));
                    }
                    ClientEvent::LocalDamage { dmg, bleed } => {
                        apply_damage = Some((dmg, bleed));
                    }
                    ClientEvent::Disconnected => {
                        status.status_line = "Disconnected from host".to_owned();
                    }
                }
            }
            status.mode = NetMode::Client;
            status.local_peer = client.local_peer();
            status.connected_players = match client.state() {
                ClientConnState::Connected => 1 + client.peers().len(),
                _ => 1,
            };
            status.rules = client.rules();
            status.room_name = client.room_name().to_owned();
            if status.mode == NetMode::Client {
                status.status_line = match client.state() {
                    ClientConnState::Connecting => "Connecting...".to_owned(),
                    ClientConnState::Connected => format!(
                        "Connected ({}/{}) · FF:{}",
                        1 + client.peers().len(),
                        client.rules().max_players,
                        if client.rules().friendly_fire {
                            "ON"
                        } else {
                            "OFF"
                        }
                    ),
                    ClientConnState::Rejected(r) => format!("Rejected: {r:?}"),
                    ClientConnState::Disconnected => "Disconnected".to_owned(),
                };
            }
        }
    }

    if synced_doors_changed
        && let (Some(obs), Some(scav)) = (io.obstacles.as_deref(), io.scavenge.as_deref_mut())
    {
        scav.closed_doors = obs.doors().closed_ids();
        scav.barricaded_doors = obs.doors().barricaded_ids();
    }

    let local_pos = Vec2::new(pose.pos[0], pose.pos[1]);
    for (origin, kind) in remote_shots_sfx {
        let dist = origin.xz().distance(local_pos);
        io.sfx.write(SfxEvent::Gunshot {
            kind,
            dist,
            indoor: false,
        });
    }

    if let Some((dmg, bleed)) = apply_damage
        && let Some(game) = io.game.as_deref_mut()
        && !game.over
    {
        game.hp -= dmg;
        let new_bleed = bleed && !game.bleed;
        game.bleed |= bleed;
        io.hits.write(PlayerHit {
            dmg,
            cause: HitCause::Rifle,
            bleed: new_bleed,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;
    use std::time::Duration;

    use crate::human::{Driver, Humanoid, anim::AnimState};

    use super::protocol::{
        ClientMessage, HEADER_BYTES, MAX_PACKET_BYTES, PROTOCOL_MAGIC, PacketHeader, RejectReason,
        RoomRules, RuleToggle, ServerMessage, decode_frame, encode_frame,
    };
    use super::survivors::RemotePlayer;
    use super::transport::{LanBroadcaster, LanBrowser, UdpEndpoint};

    #[test]
    fn wire_codec_rejects_bad_magic_version_and_oversized_packets() {
        let hdr = PacketHeader {
            magic: PROTOCOL_MAGIC,
            protocol_version: protocol::PROTOCOL_VERSION,
            channel: protocol::ChannelKind::Reliable,
            flags: 0,
            seq: 7,
            ack: 5,
            ack_bits: 0b101,
        };
        let encoded = encode_frame(hdr, &ClientMessage::Ping(42)).unwrap();
        assert!(encoded.len() <= MAX_PACKET_BYTES);
        let (decoded_hdr, decoded_msg) = decode_frame::<ClientMessage>(&encoded).unwrap();
        assert_eq!(decoded_hdr, hdr);
        assert_eq!(decoded_msg, Some(ClientMessage::Ping(42)));

        let mut bad_magic = encoded.clone();
        bad_magic[0] = b'X';
        assert!(decode_frame::<ClientMessage>(&bad_magic).is_err());

        let mut bad_ver = encoded.clone();
        bad_ver[4] = 99;
        assert!(decode_frame::<ClientMessage>(&bad_ver).is_err());

        assert!(decode_frame::<ClientMessage>(&[0u8; HEADER_BYTES - 1]).is_err());

        let huge_closed: Vec<u32> = (1..400).collect();
        let err = encode_frame(
            hdr,
            &ServerMessage::DoorSnapshotChunk {
                index: 0,
                total: 1,
                closed: huge_closed,
                barricaded: Vec::new(),
            },
        );
        assert_eq!(err, Err(protocol::CodecError::PacketTooLarge));
    }

    #[test]
    fn room_rules_sanitizes_player_cap_and_applies_all_toggles() {
        let mut rules = RoomRules {
            max_players: 99,
            friendly_fire: false,
            pvp_loot_drop: true,
            ..RoomRules::default()
        }
        .sanitized();
        assert_eq!(rules.max_players, 16);
        assert!(!rules.pvp_loot_drop);

        rules.apply_toggle(RuleToggle::MaxPlayers(1));
        assert_eq!(rules.max_players, 2);
        rules.apply_toggle(RuleToggle::MaxPlayers(8));
        assert_eq!(rules.max_players, 8);
        rules.apply_toggle(RuleToggle::FriendlyFire(true));
        rules.apply_toggle(RuleToggle::PvpLootDrop(true));
        assert!(rules.friendly_fire && rules.pvp_loot_drop);
        rules.apply_toggle(RuleToggle::FriendlyFire(false));
        assert!(!rules.pvp_loot_drop);
        rules.apply_toggle(RuleToggle::AllowTrade(false));
        rules.apply_toggle(RuleToggle::SharedShelter(false));
        assert!(!rules.allow_trade && !rules.shared_shelter);
    }

    #[test]
    fn cli_config_parses_host_join_and_rule_flags() {
        let offline = NetConfig::parse_args(["--qa", "--host", "37911"]);
        assert_eq!(offline.initial_mode, NetMode::Offline);

        let host = NetConfig::parse_args([
            "--host",
            "38100",
            "--max-players",
            "12",
            "--friendly-fire",
            "--pvp-loot-drop",
            "--room",
            "TaipeiServer",
            "--name",
            "HostOne",
        ]);
        assert_eq!(host.initial_mode, NetMode::Host);
        assert_eq!(host.bind_port, 38100);
        assert_eq!(host.rules.max_players, 12);
        assert!(host.rules.friendly_fire && host.rules.pvp_loot_drop);
        assert_eq!(host.room_name, "TaipeiServer");
        assert_eq!(host.player_name, "HostOne");

        let client = NetConfig::parse_args(["--join", "127.0.0.1:38100", "--name", "ClientA"]);
        assert_eq!(client.initial_mode, NetMode::Client);
        assert_eq!(
            client.connect_addr,
            Some("127.0.0.1:38100".parse().unwrap())
        );
        assert_eq!(client.player_name, "ClientA");
    }

    #[test]
    fn lan_beacon_roundtrip_and_browser_ttl_expiry() {
        let mut browser = LanBrowser::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let discovery_addr = browser.local_addr().unwrap();
        let mut broadcaster = LanBroadcaster::with_target(discovery_addr).unwrap();
        let beacon = protocol::LanBeacon {
            room_name: "Wanhua Co-op".to_owned(),
            game_port: 37_911,
            players: 3,
            max_players: 8,
            friendly_fire: true,
            ..protocol::LanBeacon::default()
        };
        let t0 = Instant::now();
        broadcaster.tick(t0, &beacon);
        let rooms = browser.poll(t0 + Duration::from_millis(20));
        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].room_name, "Wanhua Co-op");
        assert_eq!(rooms[0].players, 3);
        assert_eq!(rooms[0].max_players, 8);
        assert!(rooms[0].friendly_fire);

        // Expires after > 4s without refresh.
        let expired = browser.poll(t0 + Duration::from_secs(6));
        assert!(expired.is_empty());
    }

    #[test]
    fn reliable_channel_retransmits_acknowledges_and_deduplicates() {
        let mut sender = UdpEndpoint::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let receiver = UdpEndpoint::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let mut receiver = receiver;
        let rx_addr = receiver.local_addr().unwrap();

        // Simulate one dropped datagram via an intermediary filter socket on the first send.
        let proxy = UdpSocket::bind("127.0.0.1:0").unwrap();
        proxy.set_nonblocking(true).unwrap();
        let proxy_addr = proxy.local_addr().unwrap();

        let t0 = Instant::now();
        sender
            .send_reliable(proxy_addr, &ClientMessage::Ping(777), t0)
            .unwrap();
        assert_eq!(sender.pending_reliable(proxy_addr), 1);

        // Read and intentionally drop the first transmission inside proxy.
        let mut drop_buf = [0u8; MAX_PACKET_BYTES];
        let (n, _) = proxy.recv_from(&mut drop_buf).unwrap();
        assert!(n > 0);
        assert!(receiver.poll_recv::<ClientMessage>(t0).is_empty());

        // Advance time > 120ms so sender retransmits, this time directly to receiver.
        let t1 = t0 + Duration::from_millis(160);
        sender.flush(t1);
        let (n, _) = proxy.recv_from(&mut drop_buf).unwrap();
        // Forward retransmission to real receiver AND feed a duplicate copy too.
        let _ = proxy.send_to(&drop_buf[..n], rx_addr);
        let _ = proxy.send_to(&drop_buf[..n], rx_addr);

        let delivered = receiver.poll_recv::<ClientMessage>(t1);
        assert_eq!(
            delivered.len(),
            1,
            "duplicate reliable packet must deliver once"
        );
        assert_eq!(delivered[0].1, ClientMessage::Ping(777));

        // Let receiver flush ACK back to sender (repointing via direct send for test simplicity).
        let t2 = t1 + Duration::from_millis(10);
        let mut direct_sender = UdpEndpoint::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        direct_sender
            .send_reliable(rx_addr, &ClientMessage::Ping(888), t2)
            .unwrap();
        let got = receiver.poll_recv::<ClientMessage>(t2);
        assert_eq!(got.len(), 1);
        receiver.flush(t2 + Duration::from_millis(5));
        let _ = direct_sender.poll_recv::<ServerMessage>(t2 + Duration::from_millis(10));
        assert_eq!(
            direct_sender.pending_reliable(rx_addr),
            0,
            "ACK must clear pending reliable queue"
        );
    }

    #[test]
    fn host_accepts_up_to_eight_players_and_rejects_ninth_with_room_full() {
        let mut t = Instant::now();
        let rules = RoomRules {
            max_players: 8,
            ..RoomRules::default()
        };
        let mut host = HostSession::start(
            "127.0.0.1:0".parse().unwrap(),
            None,
            "LAN8".to_owned(),
            rules,
        )
        .unwrap();
        let host_addr = host.local_addr().unwrap();

        let mut clients = Vec::new();
        for idx in 2..=8 {
            let app = PlayerAppearance {
                name: format!("P{idx}"),
                ..PlayerAppearance::default()
            };
            clients.push(
                ClientSession::connect("127.0.0.1:0".parse().unwrap(), host_addr, app, t).unwrap(),
            );
        }

        let host_app = PlayerAppearance::default();
        let host_pose = PlayerPose::default();
        for step in 0..8 {
            t += Duration::from_millis(30);
            let _ = host.tick(t, &host_app, host_pose, &[], &[]);
            for c in &mut clients {
                let _ = c.tick(
                    t,
                    step as f64 * 0.03,
                    &PlayerAppearance::default(),
                    host_pose,
                );
            }
        }
        assert_eq!(host.total_players(), 8);
        assert!(
            clients
                .iter()
                .all(|c| matches!(c.state(), ClientConnState::Connected))
        );

        let mut ninth = ClientSession::connect(
            "127.0.0.1:0".parse().unwrap(),
            host_addr,
            PlayerAppearance::default(),
            t,
        )
        .unwrap();
        for step in 0..5 {
            t += Duration::from_millis(30);
            let _ = host.tick(t, &host_app, host_pose, &[], &[]);
            let _ = ninth.tick(
                t,
                step as f64 * 0.03,
                &PlayerAppearance::default(),
                host_pose,
            );
        }
        assert_eq!(
            ninth.state(),
            &ClientConnState::Rejected(RejectReason::RoomFull)
        );
        assert_eq!(host.total_players(), 8);
    }

    #[test]
    fn loopback_host_and_two_clients_sync_poses_appearances_doors_and_rules() {
        let mut t = Instant::now();
        let mut host = HostSession::start(
            "127.0.0.1:0".parse().unwrap(),
            None,
            "TestRoom".to_owned(),
            RoomRules::default(),
        )
        .unwrap();
        let host_addr = host.local_addr().unwrap();

        let mut app1 = PlayerAppearance {
            name: "Alice".to_owned(),
            role_id: "nurse".to_owned(),
            female: true,
            gun: "t91".to_owned(),
            ..PlayerAppearance::default()
        };
        let app2 = PlayerAppearance {
            name: "Bob".to_owned(),
            role_id: "courier".to_owned(),
            gun: "m870".to_owned(),
            ..PlayerAppearance::default()
        };
        let mut c1 =
            ClientSession::connect("127.0.0.1:0".parse().unwrap(), host_addr, app1.clone(), t)
                .unwrap();
        let mut c2 =
            ClientSession::connect("127.0.0.1:0".parse().unwrap(), host_addr, app2.clone(), t)
                .unwrap();

        let host_app = PlayerAppearance {
            name: "Leader".to_owned(),
            role_id: "police".to_owned(),
            ..PlayerAppearance::default()
        };
        let mut closed = vec![42u32, 99u32];
        let mut bar = vec![99u32];
        let pose_host = PlayerPose {
            pos: [10.0, 20.0],
            yaw: 0.5,
            speed: 3.4,
            anim: AnimCode::Run,
            ..PlayerPose::default()
        };
        let pose1 = PlayerPose {
            pos: [14.0, 22.0],
            yaw: 1.2,
            speed: 1.8,
            anim: AnimCode::Walk,
            ..PlayerPose::default()
        };
        let pose2 = PlayerPose {
            pos: [8.0, 18.0],
            yaw: -0.7,
            speed: 0.0,
            anim: AnimCode::Idle,
            ..PlayerPose::default()
        };

        let mut c1_got_snapshot = false;
        let mut c2_got_door_change = false;
        let mut c1_got_rules = false;
        for step in 0..16 {
            t += Duration::from_millis(35);
            if step == 4 {
                c1.send_door_request(42, true, false, t);
                app1.vest = "rocvest".to_owned();
                host.set_rule(RuleToggle::FriendlyFire(true), t);
            }
            for ev in host.tick(t, &host_app, pose_host, &closed, &bar) {
                if let HostEvent::DoorRequested {
                    building_id,
                    open,
                    barricaded,
                    ..
                } = ev
                {
                    if open {
                        closed.retain(|&id| id != building_id);
                    } else if !closed.contains(&building_id) {
                        closed.push(building_id);
                    }
                    if barricaded {
                        if !bar.contains(&building_id) {
                            bar.push(building_id);
                        }
                    } else {
                        bar.retain(|&id| id != building_id);
                    }
                    host.broadcast_door_change(building_id, open, barricaded, t);
                }
            }
            for ev in c1.tick(t, step as f64 * 0.035, &app1, pose1) {
                if matches!(ev, ClientEvent::DoorSnapshot { .. }) {
                    c1_got_snapshot = true;
                }
                if let ClientEvent::RulesUpdated(r) = ev {
                    c1_got_rules = r.friendly_fire;
                }
            }
            for ev in c2.tick(t, step as f64 * 0.035, &app2, pose2) {
                if let ClientEvent::DoorChanged {
                    building_id: 42,
                    open: true,
                    ..
                } = ev
                {
                    c2_got_door_change = true;
                }
            }
        }

        assert!(c1_got_snapshot && c2_got_door_change && c1_got_rules);
        let c1_peer = c1.local_peer().unwrap();
        let c2_peer = c2.local_peer().unwrap();
        assert_eq!(c2.peers()[&c1_peer].appearance.vest, "rocvest");
        let sampled_c1_on_c2 = c2.peers()[&c1_peer].sample_pose(t);
        assert!((sampled_c1_on_c2.pos[0] - 14.0).abs() < 0.1);
        assert_eq!(host.peers()[&c2_peer].pose.pos, [8.0, 18.0]);
    }

    #[test]
    fn friendly_fire_toggle_blocks_and_allows_player_damage_authoritatively() {
        let mut t = Instant::now();
        let mut host = HostSession::start(
            "127.0.0.1:0".parse().unwrap(),
            None,
            "FFTest".to_owned(),
            RoomRules {
                friendly_fire: false,
                ..RoomRules::default()
            },
        )
        .unwrap();
        let host_addr = host.local_addr().unwrap();
        let mut c1 = ClientSession::connect(
            "127.0.0.1:0".parse().unwrap(),
            host_addr,
            PlayerAppearance::default(),
            t,
        )
        .unwrap();
        let mut c2 = ClientSession::connect(
            "127.0.0.1:0".parse().unwrap(),
            host_addr,
            PlayerAppearance::default(),
            t,
        )
        .unwrap();

        let zero_pose = PlayerPose::default();
        let zero_app = PlayerAppearance::default();
        for step in 0..8 {
            t += Duration::from_millis(30);
            let _ = host.tick(t, &zero_app, zero_pose, &[], &[]);
            let _ = c1.tick(t, step as f64 * 0.03, &zero_app, zero_pose);
            let _ = c2.tick(t, step as f64 * 0.03, &zero_app, zero_pose);
        }
        let c2_peer = c2.local_peer().unwrap();

        // Authoritative host must drop forged ClientMessage attack while friendly_fire == false.
        assert!(!host.send_damage_to_peer(c2_peer, 25.0, true, t));
        c1.send_damage_request_raw(c2_peer, 25.0, true, t);
        let mut damaged_while_off = false;
        for step in 0..6 {
            t += Duration::from_millis(30);
            let _ = host.tick(t, &zero_app, zero_pose, &[], &[]);
            let _ = c1.tick(t, step as f64 * 0.03, &zero_app, zero_pose);
            for ev in c2.tick(t, step as f64 * 0.03, &zero_app, zero_pose) {
                if matches!(ev, ClientEvent::LocalDamage { .. }) {
                    damaged_while_off = true;
                }
            }
        }
        assert!(!damaged_while_off);

        // Turn friendly_fire ON, verify ClientEvent::LocalDamage arrives on victim.
        host.set_rule(RuleToggle::FriendlyFire(true), t);
        for step in 0..6 {
            t += Duration::from_millis(30);
            let _ = host.tick(t, &zero_app, zero_pose, &[], &[]);
            let _ = c1.tick(t, step as f64 * 0.03, &zero_app, zero_pose);
            let _ = c2.tick(t, step as f64 * 0.03, &zero_app, zero_pose);
        }
        c1.send_damage_request(c2_peer, 18.0, true, t);
        let mut received = None;
        for step in 0..6 {
            t += Duration::from_millis(30);
            let _ = host.tick(t, &zero_app, zero_pose, &[], &[]);
            let _ = c1.tick(t, step as f64 * 0.03, &zero_app, zero_pose);
            for ev in c2.tick(t, step as f64 * 0.03, &zero_app, zero_pose) {
                if let ClientEvent::LocalDamage { dmg, bleed } = ev {
                    received = Some((dmg, bleed));
                }
            }
        }
        assert_eq!(received, Some((18.0, true)));
    }

    #[test]
    fn ecs_remote_players_render_as_ally_rigs_without_breaking_single_local_player() {
        let mut t = Instant::now();
        let mut host = HostSession::start(
            "127.0.0.1:0".parse().unwrap(),
            None,
            "ECSRoom".to_owned(),
            RoomRules::default(),
        )
        .unwrap();
        let host_addr = host.local_addr().unwrap();
        let guest_app = PlayerAppearance {
            name: "Guest".to_owned(),
            role_id: "nurse".to_owned(),
            female: true,
            gun: "t75p".to_owned(),
            ..PlayerAppearance::default()
        };
        let mut client = ClientSession::connect(
            "127.0.0.1:0".parse().unwrap(),
            host_addr,
            guest_app.clone(),
            t,
        )
        .unwrap();
        let guest_pose = PlayerPose {
            pos: [120.0, -90.0],
            yaw: 0.75,
            speed: 2.5,
            anim: AnimCode::Walk,
            hp: 85.0,
            ..PlayerPose::default()
        };
        let zero_app = PlayerAppearance::default();
        for step in 0..8 {
            t += Duration::from_millis(30);
            let _ = host.tick(t, &zero_app, PlayerPose::default(), &[], &[]);
            let _ = client.tick(t, step as f64 * 0.03, &guest_app, guest_pose);
        }

        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.insert_resource(NetRuntime {
            session: ActiveSession::Host(host),
            ..NetRuntime::default()
        });
        app.init_resource::<ActiveSurvivors>();
        app.world_mut()
            .spawn((Player, Transform::from_xyz(100.0, 0.0, -80.0)));
        app.add_systems(
            Update,
            (sync_remote_players, refresh_active_survivors).chain(),
        );
        app.update();

        let world = app.world_mut();
        assert_eq!(
            world
                .query_filtered::<Entity, With<Player>>()
                .iter(world)
                .count(),
            1,
            "Remote players must never add extra Player markers"
        );
        let remotes: Vec<_> = world
            .query::<(&RemotePlayer, &Humanoid, &Transform)>()
            .iter(world)
            .collect();
        assert_eq!(remotes.len(), 1);
        assert_eq!(remotes[0].1.driver, Driver::Ally);
        assert_eq!(remotes[0].1.opts.outfit, "nurse");
        assert!(remotes[0].1.opts.female);
        assert_eq!(remotes[0].1.opts.gun, "t75p");
        assert!((remotes[0].2.translation.x - 120.0).abs() < 0.01);

        let active = world.resource::<ActiveSurvivors>();
        assert_eq!(active.count(), 2);
        let nearest = active.nearest_alive(Vec2::new(119.0, -89.0)).unwrap();
        assert!(!nearest.is_local);
        assert!(active.any_within(Vec2::new(100.5, -80.5), 2.0));
        let _ = AnimState::from(AnimCode::Walk);
    }
}
