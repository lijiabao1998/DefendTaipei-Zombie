//! Authoritative Host and interpolated Client session state machines shared
//! identically by LAN Listen-Server and VPS Dedicated-Server deployments.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::world_lore::{WORLD_ID, WORLD_REVISION};

use super::protocol::{
    ClientMessage, DOOR_CHUNK_LIMIT, GunFamCode, LanBeacon, LeaveReason, MAX_POSES_PER_SNAPSHOT,
    PROTOCOL_VERSION, PeerId, PeerProfile, PlayerAppearance, PlayerPose, RejectReason, RoomRules,
    RuleToggle, ServerMessage, SnapshotEntry, sanitize_label,
};
use super::transport::{LanBroadcaster, UdpEndpoint};

const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(50); // 20 Hz
const HELLO_RETRY_INTERVAL: Duration = Duration::from_millis(500);
const HELLO_MAX_ATTEMPTS: u32 = 10;
const INTERP_WINDOW_SECS: f32 = 0.08;

#[derive(Clone, Debug)]
pub struct ConnectedPeer {
    pub peer: PeerId,
    pub addr: SocketAddr,
    pub appearance: PlayerAppearance,
    pub pose: PlayerPose,
}

#[derive(Clone, Debug)]
pub enum HostEvent {
    PeerJoined(PeerProfile),
    PeerLeft {
        peer: PeerId,
        reason: LeaveReason,
    },
    DoorRequested {
        from: PeerId,
        building_id: u32,
        open: bool,
        barricaded: bool,
    },
    RemoteShot {
        peer: PeerId,
        origin: [f32; 3],
        fam: GunFamCode,
    },
    LocalDamage {
        source: PeerId,
        dmg: f32,
        bleed: bool,
    },
}

pub struct HostSession {
    endpoint: UdpEndpoint,
    rules: RoomRules,
    room_name: String,
    peers: BTreeMap<PeerId, ConnectedPeer>,
    addr_to_peer: HashMap<SocketAddr, PeerId>,
    next_peer_id: u32,
    tick: u32,
    last_snapshot: Option<Instant>,
    broadcaster: Option<LanBroadcaster>,
}

impl HostSession {
    pub fn start(
        bind_addr: SocketAddr,
        discovery_target: Option<SocketAddr>,
        room_name: String,
        rules: RoomRules,
    ) -> std::io::Result<Self> {
        let endpoint = UdpEndpoint::bind(bind_addr)?;
        let broadcaster =
            discovery_target.and_then(|target| LanBroadcaster::with_target(target).ok());
        Ok(Self {
            endpoint,
            rules: rules.sanitized(),
            room_name: sanitize_label(&room_name, 32, "Wanhua LAN"),
            peers: BTreeMap::new(),
            addr_to_peer: HashMap::new(),
            next_peer_id: PeerId::HOST.0 + 1,
            tick: 0,
            last_snapshot: None,
            broadcaster,
        })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.endpoint.local_addr()
    }

    pub fn rules(&self) -> RoomRules {
        self.rules
    }

    pub fn room_name(&self) -> &str {
        &self.room_name
    }

    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }

    pub fn total_players(&self) -> usize {
        1 + self.peers.len()
    }

    pub fn peers(&self) -> &BTreeMap<PeerId, ConnectedPeer> {
        &self.peers
    }

    pub fn set_rule(&mut self, toggle: RuleToggle, now: Instant) -> RoomRules {
        self.rules.apply_toggle(toggle);
        let msg = ServerMessage::RulesUpdated(self.rules);
        for peer in self.peers.values() {
            let _ = self.endpoint.send_reliable(peer.addr, &msg, now);
        }
        self.rules
    }

    pub fn broadcast_host_appearance(&mut self, appearance: &PlayerAppearance, now: Instant) {
        let msg = ServerMessage::PeerAppearance {
            peer: PeerId::HOST,
            appearance: appearance.clone().sanitized(),
        };
        for peer in self.peers.values() {
            let _ = self.endpoint.send_reliable(peer.addr, &msg, now);
        }
    }

    pub fn broadcast_door_change(
        &mut self,
        building_id: u32,
        open: bool,
        barricaded: bool,
        now: Instant,
    ) {
        let msg = ServerMessage::DoorChanged {
            building_id,
            open,
            barricaded,
        };
        for peer in self.peers.values() {
            let _ = self.endpoint.send_reliable(peer.addr, &msg, now);
        }
    }

    pub fn broadcast_host_shot(&mut self, origin: [f32; 3], fam: GunFamCode, now: Instant) {
        let msg = ServerMessage::RemoteShot {
            peer: PeerId::HOST,
            origin,
            fam,
        };
        for peer in self.peers.values() {
            let _ = self.endpoint.send_reliable(peer.addr, &msg, now);
        }
    }

    pub fn send_damage_to_peer(
        &mut self,
        target: PeerId,
        dmg: f32,
        bleed: bool,
        now: Instant,
    ) -> bool {
        if !self.rules.friendly_fire || !dmg.is_finite() || dmg <= 0.0 {
            return false;
        }
        let Some(peer) = self.peers.get(&target) else {
            return false;
        };
        let msg = ServerMessage::ApplyDamage {
            target,
            dmg: dmg.clamp(0.0, 200.0),
            bleed,
        };
        self.endpoint.send_reliable(peer.addr, &msg, now).is_ok()
    }

    pub fn tick(
        &mut self,
        now: Instant,
        host_appearance: &PlayerAppearance,
        host_pose: PlayerPose,
        closed_doors: &[u32],
        barricaded_doors: &[u32],
    ) -> Vec<HostEvent> {
        let mut events = Vec::new();
        let incoming = self.endpoint.poll_recv::<ClientMessage>(now);
        for (src, msg) in incoming {
            match msg {
                ClientMessage::Hello {
                    protocol_version,
                    world_id,
                    world_revision,
                    appearance,
                } => {
                    if protocol_version != PROTOCOL_VERSION
                        || world_id != WORLD_ID
                        || world_revision != WORLD_REVISION
                    {
                        let _ = self.endpoint.send_reliable(
                            src,
                            &ServerMessage::Rejected {
                                reason: RejectReason::VersionMismatch,
                            },
                            now,
                        );
                        continue;
                    }
                    if let Some(&existing_id) = self.addr_to_peer.get(&src) {
                        self.send_initial_sync(
                            src,
                            existing_id,
                            host_appearance,
                            host_pose,
                            closed_doors,
                            barricaded_doors,
                            now,
                        );
                        continue;
                    }
                    if 1 + self.peers.len() >= self.rules.max_players as usize {
                        let _ = self.endpoint.send_reliable(
                            src,
                            &ServerMessage::Rejected {
                                reason: RejectReason::RoomFull,
                            },
                            now,
                        );
                        continue;
                    }
                    let assigned = PeerId(self.next_peer_id);
                    self.next_peer_id += 1;
                    let clean_app = appearance.sanitized();
                    let profile = PeerProfile {
                        peer: assigned,
                        appearance: clean_app.clone(),
                        pose: host_pose,
                    };
                    let joined_msg = ServerMessage::PeerJoined(profile.clone());
                    for other in self.peers.values() {
                        let _ = self.endpoint.send_reliable(other.addr, &joined_msg, now);
                    }
                    self.addr_to_peer.insert(src, assigned);
                    self.peers.insert(
                        assigned,
                        ConnectedPeer {
                            peer: assigned,
                            addr: src,
                            appearance: clean_app,
                            pose: host_pose,
                        },
                    );
                    self.send_initial_sync(
                        src,
                        assigned,
                        host_appearance,
                        host_pose,
                        closed_doors,
                        barricaded_doors,
                        now,
                    );
                    events.push(HostEvent::PeerJoined(profile));
                }
                ClientMessage::InputState { pose } => {
                    if !pose.is_valid() {
                        continue;
                    }
                    if let Some(peer) = self.peer_mut_by_addr(src) {
                        peer.pose = pose;
                    }
                }
                ClientMessage::UpdateAppearance(appearance) => {
                    let Some(&sender) = self.addr_to_peer.get(&src) else {
                        continue;
                    };
                    let clean = appearance.sanitized();
                    if let Some(peer) = self.peers.get_mut(&sender) {
                        peer.appearance = clean.clone();
                    }
                    let msg = ServerMessage::PeerAppearance {
                        peer: sender,
                        appearance: clean,
                    };
                    for other in self.peers.values().filter(|p| p.peer != sender) {
                        let _ = self.endpoint.send_reliable(other.addr, &msg, now);
                    }
                }
                ClientMessage::SetDoor {
                    building_id,
                    open,
                    barricaded,
                } => {
                    if let Some(&sender) = self.addr_to_peer.get(&src) {
                        events.push(HostEvent::DoorRequested {
                            from: sender,
                            building_id,
                            open,
                            barricaded,
                        });
                    }
                }
                ClientMessage::FireShot { origin, fam } => {
                    if !origin.iter().all(|v| v.is_finite()) {
                        continue;
                    }
                    let Some(&sender) = self.addr_to_peer.get(&src) else {
                        continue;
                    };
                    let msg = ServerMessage::RemoteShot {
                        peer: sender,
                        origin,
                        fam,
                    };
                    for other in self.peers.values().filter(|p| p.peer != sender) {
                        let _ = self.endpoint.send_reliable(other.addr, &msg, now);
                    }
                    events.push(HostEvent::RemoteShot {
                        peer: sender,
                        origin,
                        fam,
                    });
                }
                ClientMessage::PlayerDamageRequest { target, dmg, bleed } => {
                    let Some(&sender) = self.addr_to_peer.get(&src) else {
                        continue;
                    };
                    if !self.rules.friendly_fire
                        || target == sender
                        || !dmg.is_finite()
                        || dmg <= 0.0
                    {
                        continue;
                    }
                    let clamped = dmg.clamp(0.0, 200.0);
                    if target == PeerId::HOST {
                        events.push(HostEvent::LocalDamage {
                            source: sender,
                            dmg: clamped,
                            bleed,
                        });
                    } else if let Some(victim) = self.peers.get(&target) {
                        let msg = ServerMessage::ApplyDamage {
                            target,
                            dmg: clamped,
                            bleed,
                        };
                        let _ = self.endpoint.send_reliable(victim.addr, &msg, now);
                    }
                }
                ClientMessage::Ping(token) => {
                    let _ = self
                        .endpoint
                        .send_unreliable(src, &ServerMessage::Pong(token), now);
                }
                ClientMessage::Disconnect => {
                    if let Some(removed) = self.remove_by_addr(src) {
                        self.broadcast_peer_left(removed, LeaveReason::Disconnected, now);
                        events.push(HostEvent::PeerLeft {
                            peer: removed,
                            reason: LeaveReason::Disconnected,
                        });
                    }
                }
            }
        }

        let timed_out = self.endpoint.flush(now);
        for addr in timed_out {
            if let Some(removed) = self.remove_by_addr(addr) {
                self.broadcast_peer_left(removed, LeaveReason::Timeout, now);
                events.push(HostEvent::PeerLeft {
                    peer: removed,
                    reason: LeaveReason::Timeout,
                });
            }
        }

        if self
            .last_snapshot
            .is_none_or(|prev| now.duration_since(prev) >= SNAPSHOT_INTERVAL)
        {
            self.last_snapshot = Some(now);
            self.broadcast_world_snapshot(host_pose, now);
        }

        let players = self.total_players().min(u8::MAX as usize) as u8;
        let max_players = self.rules.max_players;
        let friendly_fire = self.rules.friendly_fire;
        let room_name = self.room_name.clone();
        if let Some(broadcaster) = &mut self.broadcaster
            && let Ok(local) = self.endpoint.local_addr()
        {
            let beacon = LanBeacon {
                protocol_version: PROTOCOL_VERSION,
                world_id: WORLD_ID.to_owned(),
                world_revision: WORLD_REVISION,
                room_name,
                game_port: local.port(),
                players,
                max_players,
                friendly_fire,
            };
            broadcaster.tick(now, &beacon);
        }

        events
    }

    pub fn shutdown(&mut self, now: Instant) {
        for peer in self.peers.values() {
            let _ = self.endpoint.send_reliable(
                peer.addr,
                &ServerMessage::PeerLeft {
                    peer: PeerId::HOST,
                    reason: LeaveReason::Disconnected,
                },
                now,
            );
        }
        let _ = self.endpoint.flush(now);
    }

    #[allow(clippy::too_many_arguments)]
    fn send_initial_sync(
        &mut self,
        dest: SocketAddr,
        assigned: PeerId,
        host_appearance: &PlayerAppearance,
        host_pose: PlayerPose,
        closed_doors: &[u32],
        barricaded_doors: &[u32],
        now: Instant,
    ) {
        let closed_chunks: Vec<Vec<u32>> = closed_doors
            .chunks(DOOR_CHUNK_LIMIT)
            .map(|c| c.to_vec())
            .collect();
        let bar_chunks: Vec<Vec<u32>> = barricaded_doors
            .chunks(DOOR_CHUNK_LIMIT)
            .map(|c| c.to_vec())
            .collect();
        let door_total_chunks = closed_chunks.len().max(bar_chunks.len()).max(1) as u16;
        let _ = self.endpoint.send_reliable(
            dest,
            &ServerMessage::Welcome {
                assigned_peer: assigned,
                room_name: self.room_name.clone(),
                rules: self.rules,
                door_total_chunks,
            },
            now,
        );
        for index in 0..door_total_chunks {
            let chunk = ServerMessage::DoorSnapshotChunk {
                index,
                total: door_total_chunks,
                closed: closed_chunks
                    .get(index as usize)
                    .cloned()
                    .unwrap_or_default(),
                barricaded: bar_chunks.get(index as usize).cloned().unwrap_or_default(),
            };
            let _ = self.endpoint.send_reliable(dest, &chunk, now);
        }
        let host_profile = PeerProfile {
            peer: PeerId::HOST,
            appearance: host_appearance.clone().sanitized(),
            pose: host_pose,
        };
        let _ = self
            .endpoint
            .send_reliable(dest, &ServerMessage::PeerJoined(host_profile), now);
        for peer in self.peers.values().filter(|p| p.peer != assigned) {
            let _ = self.endpoint.send_reliable(
                dest,
                &ServerMessage::PeerJoined(PeerProfile {
                    peer: peer.peer,
                    appearance: peer.appearance.clone(),
                    pose: peer.pose,
                }),
                now,
            );
        }
    }

    fn broadcast_world_snapshot(&mut self, host_pose: PlayerPose, now: Instant) {
        if self.peers.is_empty() {
            return;
        }
        self.tick = self.tick.wrapping_add(1);
        let mut all_entries = Vec::with_capacity(1 + self.peers.len());
        all_entries.push(SnapshotEntry {
            peer: PeerId::HOST,
            pose: host_pose,
        });
        for peer in self.peers.values() {
            all_entries.push(SnapshotEntry {
                peer: peer.peer,
                pose: peer.pose,
            });
        }
        for chunk in all_entries.chunks(MAX_POSES_PER_SNAPSHOT) {
            let msg = ServerMessage::WorldSnapshot {
                tick: self.tick,
                entries: chunk.to_vec(),
            };
            for peer in self.peers.values() {
                let _ = self.endpoint.send_unreliable(peer.addr, &msg, now);
            }
        }
    }

    fn peer_mut_by_addr(&mut self, addr: SocketAddr) -> Option<&mut ConnectedPeer> {
        let id = *self.addr_to_peer.get(&addr)?;
        self.peers.get_mut(&id)
    }

    fn remove_by_addr(&mut self, addr: SocketAddr) -> Option<PeerId> {
        let id = self.addr_to_peer.remove(&addr)?;
        self.peers.remove(&id);
        self.endpoint.remove_peer(addr);
        Some(id)
    }

    fn broadcast_peer_left(&mut self, removed: PeerId, reason: LeaveReason, now: Instant) {
        let msg = ServerMessage::PeerLeft {
            peer: removed,
            reason,
        };
        for peer in self.peers.values() {
            let _ = self.endpoint.send_reliable(peer.addr, &msg, now);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientConnState {
    Connecting,
    Connected,
    Rejected(RejectReason),
    Disconnected,
}

#[derive(Clone, Debug)]
pub struct RemotePeerState {
    pub peer: PeerId,
    pub appearance: PlayerAppearance,
    pub prev_pose: PlayerPose,
    pub target_pose: PlayerPose,
    pub received_at: Instant,
    pub last_shot_at: Option<f64>,
}

impl RemotePeerState {
    fn new(profile: PeerProfile, now: Instant) -> Self {
        Self {
            peer: profile.peer,
            appearance: profile.appearance,
            prev_pose: profile.pose,
            target_pose: profile.pose,
            received_at: now,
            last_shot_at: None,
        }
    }

    fn push_pose(&mut self, pose: PlayerPose, now: Instant) {
        self.prev_pose = self.sample_pose(now);
        self.target_pose = pose;
        self.received_at = now;
    }

    pub fn sample_pose(&self, now: Instant) -> PlayerPose {
        let elapsed = now.duration_since(self.received_at).as_secs_f32();
        self.prev_pose.lerp(
            self.target_pose,
            (elapsed / INTERP_WINDOW_SECS).clamp(0.0, 1.0),
        )
    }
}

#[derive(Clone, Debug)]
pub enum ClientEvent {
    Connected {
        assigned_peer: PeerId,
        room_name: String,
        rules: RoomRules,
    },
    Rejected(RejectReason),
    PeerJoined(PeerId),
    PeerLeft {
        peer: PeerId,
        reason: LeaveReason,
    },
    RulesUpdated(RoomRules),
    DoorSnapshot {
        closed: Vec<u32>,
        barricaded: Vec<u32>,
    },
    DoorChanged {
        building_id: u32,
        open: bool,
        barricaded: bool,
    },
    RemoteShot {
        peer: PeerId,
        origin: [f32; 3],
        fam: GunFamCode,
    },
    LocalDamage {
        dmg: f32,
        bleed: bool,
    },
    Disconnected,
}

#[derive(Default)]
struct DoorAssembler {
    total: u16,
    chunks: BTreeMap<u16, (Vec<u32>, Vec<u32>)>,
}

pub struct ClientSession {
    endpoint: UdpEndpoint,
    server_addr: SocketAddr,
    state: ClientConnState,
    rules: RoomRules,
    room_name: String,
    local_peer: Option<PeerId>,
    peers: BTreeMap<PeerId, RemotePeerState>,
    last_sent_appearance: PlayerAppearance,
    last_hello_sent: Option<Instant>,
    hello_attempts: u32,
    last_input_sent: Option<Instant>,
    last_snapshot_tick: u32,
    doors: DoorAssembler,
}

impl ClientSession {
    pub fn connect(
        bind_addr: SocketAddr,
        server_addr: SocketAddr,
        appearance: PlayerAppearance,
        now: Instant,
    ) -> std::io::Result<Self> {
        let mut endpoint = UdpEndpoint::bind(bind_addr)?;
        let clean = appearance.sanitized();
        let _ = endpoint.send_reliable(
            server_addr,
            &ClientMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                world_id: WORLD_ID.to_owned(),
                world_revision: WORLD_REVISION,
                appearance: clean.clone(),
            },
            now,
        );
        Ok(Self {
            endpoint,
            server_addr,
            state: ClientConnState::Connecting,
            rules: RoomRules::default(),
            room_name: String::new(),
            local_peer: None,
            peers: BTreeMap::new(),
            last_sent_appearance: clean,
            last_hello_sent: Some(now),
            hello_attempts: 1,
            last_input_sent: None,
            last_snapshot_tick: 0,
            doors: DoorAssembler::default(),
        })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.endpoint.local_addr()
    }

    pub fn state(&self) -> &ClientConnState {
        &self.state
    }

    pub fn local_peer(&self) -> Option<PeerId> {
        self.local_peer
    }

    pub fn rules(&self) -> RoomRules {
        self.rules
    }

    pub fn room_name(&self) -> &str {
        &self.room_name
    }

    pub fn peers(&self) -> &BTreeMap<PeerId, RemotePeerState> {
        &self.peers
    }

    pub fn send_door_request(
        &mut self,
        building_id: u32,
        open: bool,
        barricaded: bool,
        now: Instant,
    ) {
        if self.state != ClientConnState::Connected {
            return;
        }
        let _ = self.endpoint.send_reliable(
            self.server_addr,
            &ClientMessage::SetDoor {
                building_id,
                open,
                barricaded,
            },
            now,
        );
    }

    pub fn send_fire_shot(&mut self, origin: [f32; 3], fam: GunFamCode, now: Instant) {
        if self.state != ClientConnState::Connected || !origin.iter().all(|v| v.is_finite()) {
            return;
        }
        let _ = self.endpoint.send_reliable(
            self.server_addr,
            &ClientMessage::FireShot { origin, fam },
            now,
        );
    }

    pub fn send_damage_request(&mut self, target: PeerId, dmg: f32, bleed: bool, now: Instant) {
        if self.state != ClientConnState::Connected
            || !self.rules.friendly_fire
            || !dmg.is_finite()
            || dmg <= 0.0
        {
            return;
        }
        let _ = self.endpoint.send_reliable(
            self.server_addr,
            &ClientMessage::PlayerDamageRequest {
                target,
                dmg: dmg.clamp(0.0, 200.0),
                bleed,
            },
            now,
        );
    }

    #[cfg(test)]
    pub(crate) fn send_damage_request_raw(
        &mut self,
        target: PeerId,
        dmg: f32,
        bleed: bool,
        now: Instant,
    ) {
        let _ = self.endpoint.send_reliable(
            self.server_addr,
            &ClientMessage::PlayerDamageRequest { target, dmg, bleed },
            now,
        );
    }

    pub fn disconnect(&mut self, now: Instant) {
        if self.state == ClientConnState::Connected {
            let _ = self
                .endpoint
                .send_reliable(self.server_addr, &ClientMessage::Disconnect, now);
            let _ = self.endpoint.flush(now);
        }
        self.state = ClientConnState::Disconnected;
        self.peers.clear();
    }

    pub fn tick(
        &mut self,
        now: Instant,
        sim_time_secs: f64,
        appearance: &PlayerAppearance,
        pose: PlayerPose,
    ) -> Vec<ClientEvent> {
        let mut events = Vec::new();
        let incoming = self.endpoint.poll_recv::<ServerMessage>(now);
        for (src, msg) in incoming {
            if src != self.server_addr {
                continue;
            }
            match msg {
                ServerMessage::Welcome {
                    assigned_peer,
                    room_name,
                    rules,
                    door_total_chunks,
                } => {
                    self.local_peer = Some(assigned_peer);
                    self.room_name = room_name.clone();
                    self.rules = rules.sanitized();
                    self.state = ClientConnState::Connected;
                    self.doors = DoorAssembler {
                        total: door_total_chunks.max(1),
                        chunks: BTreeMap::new(),
                    };
                    events.push(ClientEvent::Connected {
                        assigned_peer,
                        room_name,
                        rules: self.rules,
                    });
                }
                ServerMessage::Rejected { reason } => {
                    self.state = ClientConnState::Rejected(reason.clone());
                    events.push(ClientEvent::Rejected(reason));
                }
                ServerMessage::PeerJoined(profile) => {
                    if Some(profile.peer) == self.local_peer {
                        continue;
                    }
                    let id = profile.peer;
                    self.peers
                        .entry(id)
                        .and_modify(|existing| {
                            existing.appearance = profile.appearance.clone();
                            existing.push_pose(profile.pose, now);
                        })
                        .or_insert_with(|| RemotePeerState::new(profile, now));
                    events.push(ClientEvent::PeerJoined(id));
                }
                ServerMessage::PeerLeft { peer, reason } => {
                    if peer == PeerId::HOST {
                        self.state = ClientConnState::Disconnected;
                        self.peers.clear();
                        events.push(ClientEvent::Disconnected);
                    } else if self.peers.remove(&peer).is_some() {
                        events.push(ClientEvent::PeerLeft { peer, reason });
                    }
                }
                ServerMessage::PeerAppearance { peer, appearance } => {
                    if let Some(remote) = self.peers.get_mut(&peer) {
                        remote.appearance = appearance.sanitized();
                    }
                }
                ServerMessage::RulesUpdated(rules) => {
                    self.rules = rules.sanitized();
                    events.push(ClientEvent::RulesUpdated(self.rules));
                }
                ServerMessage::WorldSnapshot { tick, entries } => {
                    if tick < self.last_snapshot_tick && self.last_snapshot_tick - tick < 10_000 {
                        continue;
                    }
                    self.last_snapshot_tick = tick;
                    for entry in entries {
                        if Some(entry.peer) == self.local_peer || !entry.pose.is_valid() {
                            continue;
                        }
                        if let Some(remote) = self.peers.get_mut(&entry.peer) {
                            remote.push_pose(entry.pose, now);
                        }
                    }
                }
                ServerMessage::DoorSnapshotChunk {
                    index,
                    total,
                    closed,
                    barricaded,
                } => {
                    if total > 0 {
                        self.doors.total = total;
                        self.doors.chunks.insert(index, (closed, barricaded));
                        if self.doors.chunks.len() == self.doors.total as usize {
                            let mut all_closed = Vec::new();
                            let mut all_bar = Vec::new();
                            for (c, b) in self.doors.chunks.values() {
                                all_closed.extend_from_slice(c);
                                all_bar.extend_from_slice(b);
                            }
                            events.push(ClientEvent::DoorSnapshot {
                                closed: all_closed,
                                barricaded: all_bar,
                            });
                        }
                    }
                }
                ServerMessage::DoorChanged {
                    building_id,
                    open,
                    barricaded,
                } => {
                    events.push(ClientEvent::DoorChanged {
                        building_id,
                        open,
                        barricaded,
                    });
                }
                ServerMessage::RemoteShot { peer, origin, fam } => {
                    if Some(peer) == self.local_peer {
                        continue;
                    }
                    if let Some(remote) = self.peers.get_mut(&peer) {
                        remote.last_shot_at = Some(sim_time_secs);
                    }
                    events.push(ClientEvent::RemoteShot { peer, origin, fam });
                }
                ServerMessage::ApplyDamage { target, dmg, bleed } => {
                    if Some(target) == self.local_peer && dmg.is_finite() && dmg > 0.0 {
                        events.push(ClientEvent::LocalDamage { dmg, bleed });
                    }
                }
                ServerMessage::Pong(_) => {}
            }
        }

        let clean_app = appearance.clone().sanitized();
        match self.state {
            ClientConnState::Connecting => {
                if self
                    .last_hello_sent
                    .is_none_or(|prev| now.duration_since(prev) >= HELLO_RETRY_INTERVAL)
                {
                    if self.hello_attempts >= HELLO_MAX_ATTEMPTS {
                        self.state = ClientConnState::Disconnected;
                        events.push(ClientEvent::Disconnected);
                    } else {
                        self.hello_attempts += 1;
                        self.last_hello_sent = Some(now);
                        let _ = self.endpoint.send_reliable(
                            self.server_addr,
                            &ClientMessage::Hello {
                                protocol_version: PROTOCOL_VERSION,
                                world_id: WORLD_ID.to_owned(),
                                world_revision: WORLD_REVISION,
                                appearance: clean_app.clone(),
                            },
                            now,
                        );
                    }
                }
            }
            ClientConnState::Connected => {
                if clean_app != self.last_sent_appearance {
                    self.last_sent_appearance = clean_app.clone();
                    let _ = self.endpoint.send_reliable(
                        self.server_addr,
                        &ClientMessage::UpdateAppearance(clean_app),
                        now,
                    );
                }
                if self
                    .last_input_sent
                    .is_none_or(|prev| now.duration_since(prev) >= SNAPSHOT_INTERVAL)
                    && pose.is_valid()
                {
                    self.last_input_sent = Some(now);
                    let _ = self.endpoint.send_unreliable(
                        self.server_addr,
                        &ClientMessage::InputState { pose },
                        now,
                    );
                }
            }
            ClientConnState::Rejected(_) | ClientConnState::Disconnected => {}
        }

        let timed_out = self.endpoint.flush(now);
        if timed_out.contains(&self.server_addr)
            && matches!(
                self.state,
                ClientConnState::Connecting | ClientConnState::Connected
            )
        {
            self.state = ClientConnState::Disconnected;
            self.peers.clear();
            events.push(ClientEvent::Disconnected);
        }

        events
    }
}
