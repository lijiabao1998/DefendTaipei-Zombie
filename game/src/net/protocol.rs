//! Wire protocol, configurable room rules, and LAN beacon types for unified
//! LAN Listen-Server and VPS Dedicated-Server multiplayer.

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::combat::tuning::GunFam;
use crate::human::anim::AnimState;
use crate::world_lore::{WORLD_ID, WORLD_REVISION};

pub const PROTOCOL_MAGIC: [u8; 4] = *b"DTZN";
pub const BEACON_MAGIC: [u8; 4] = *b"DTZB";
pub const PROTOCOL_VERSION: u16 = 1;
pub const DEFAULT_GAME_PORT: u16 = 37_911;
pub const DEFAULT_DISCOVERY_PORT: u16 = 37_910;
pub const MIN_PLAYERS: u8 = 2;
pub const DEFAULT_LAN_MAX_PLAYERS: u8 = 8;
pub const MAX_VPS_PLAYERS: u8 = 16;
pub const HEADER_BYTES: usize = 20;
pub const MAX_PACKET_BYTES: usize = 1_200;
pub const MAX_BEACON_BYTES: usize = 512;
pub const DOOR_CHUNK_LIMIT: usize = 64;
pub const MAX_POSES_PER_SNAPSHOT: usize = 8;

/// Unique player identifier inside one multiplayer session (`1` is always the Host).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PeerId(pub u32);

impl PeerId {
    pub const HOST: Self = Self(1);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ChannelKind {
    Unreliable = 0,
    Reliable = 1,
    AckOnly = 2,
}

impl ChannelKind {
    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::Unreliable),
            1 => Some(Self::Reliable),
            2 => Some(Self::AckOnly),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PacketHeader {
    pub magic: [u8; 4],
    pub protocol_version: u16,
    pub channel: ChannelKind,
    pub flags: u8,
    pub seq: u32,
    pub ack: u32,
    pub ack_bits: u32,
}

impl PacketHeader {
    pub fn encode(self) -> [u8; HEADER_BYTES] {
        let mut out = [0u8; HEADER_BYTES];
        out[0..4].copy_from_slice(&self.magic);
        out[4..6].copy_from_slice(&self.protocol_version.to_le_bytes());
        out[6] = self.channel as u8;
        out[7] = self.flags;
        out[8..12].copy_from_slice(&self.seq.to_le_bytes());
        out[12..16].copy_from_slice(&self.ack.to_le_bytes());
        out[16..20].copy_from_slice(&self.ack_bits.to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < HEADER_BYTES {
            return None;
        }
        let magic: [u8; 4] = bytes[0..4].try_into().ok()?;
        let protocol_version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if magic != PROTOCOL_MAGIC || protocol_version != PROTOCOL_VERSION {
            return None;
        }
        let channel = ChannelKind::from_byte(bytes[6])?;
        Some(Self {
            magic,
            protocol_version,
            channel,
            flags: bytes[7],
            seq: u32::from_le_bytes(bytes[8..12].try_into().ok()?),
            ack: u32::from_le_bytes(bytes[12..16].try_into().ok()?),
            ack_bits: u32::from_le_bytes(bytes[16..20].try_into().ok()?),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodecError {
    PacketTooLarge,
    InvalidHeader,
    PayloadError,
}

/// Encodes a header + JSON payload into one bounded datagram (`<= MAX_PACKET_BYTES`).
pub fn encode_frame<T: Serialize>(
    header: PacketHeader,
    payload: &T,
) -> Result<Vec<u8>, CodecError> {
    let body = serde_json::to_vec(payload).map_err(|_| CodecError::PayloadError)?;
    let total = HEADER_BYTES + body.len();
    if total > MAX_PACKET_BYTES {
        return Err(CodecError::PacketTooLarge);
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&header.encode());
    out.extend_from_slice(&body);
    Ok(out)
}

/// Decodes an incoming datagram (`<= MAX_PACKET_BYTES`), rejecting invalid headers cleanly.
pub fn decode_frame<T: DeserializeOwned>(
    bytes: &[u8],
) -> Result<(PacketHeader, Option<T>), CodecError> {
    if bytes.len() > MAX_PACKET_BYTES {
        return Err(CodecError::PacketTooLarge);
    }
    let header = PacketHeader::decode(bytes).ok_or(CodecError::InvalidHeader)?;
    if header.channel == ChannelKind::AckOnly {
        return Ok((header, None));
    }
    let payload = serde_json::from_slice::<T>(&bytes[HEADER_BYTES..])
        .map_err(|_| CodecError::PayloadError)?;
    Ok((header, Some(payload)))
}

/// Room-level player interaction toggles shared across LAN and VPS sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RoomRules {
    pub max_players: u8,
    pub friendly_fire: bool,
    pub pvp_loot_drop: bool,
    pub shared_shelter: bool,
    pub shared_map_notes: bool,
    pub allow_trade: bool,
    pub sleep_requires_all: bool,
}

impl Default for RoomRules {
    fn default() -> Self {
        Self {
            max_players: DEFAULT_LAN_MAX_PLAYERS,
            friendly_fire: false,
            pvp_loot_drop: false,
            shared_shelter: true,
            shared_map_notes: true,
            allow_trade: true,
            sleep_requires_all: true,
        }
    }
}

impl RoomRules {
    pub fn sanitized(mut self) -> Self {
        self.max_players = self.max_players.clamp(MIN_PLAYERS, MAX_VPS_PLAYERS);
        if !self.friendly_fire {
            // Loot dropping on PvP is only meaningful when players can hurt each other.
            self.pvp_loot_drop = false;
        }
        self
    }

    pub fn apply_toggle(&mut self, toggle: RuleToggle) {
        match toggle {
            RuleToggle::MaxPlayers(cap) => {
                self.max_players = cap.clamp(MIN_PLAYERS, MAX_VPS_PLAYERS)
            }
            RuleToggle::FriendlyFire(v) => {
                self.friendly_fire = v;
                if !v {
                    self.pvp_loot_drop = false;
                }
            }
            RuleToggle::PvpLootDrop(v) => self.pvp_loot_drop = v && self.friendly_fire,
            RuleToggle::SharedShelter(v) => self.shared_shelter = v,
            RuleToggle::SharedMapNotes(v) => self.shared_map_notes = v,
            RuleToggle::AllowTrade(v) => self.allow_trade = v,
            RuleToggle::SleepRequiresAll(v) => self.sleep_requires_all = v,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleToggle {
    MaxPlayers(u8),
    FriendlyFire(bool),
    PvpLootDrop(bool),
    SharedShelter(bool),
    SharedMapNotes(bool),
    AllowTrade(bool),
    SleepRequiresAll(bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnimCode {
    #[default]
    Idle,
    Walk,
    Run,
    Sneak,
    Aim,
    Shoot,
    Death,
}

impl From<AnimState> for AnimCode {
    fn from(s: AnimState) -> Self {
        match s {
            AnimState::Idle => Self::Idle,
            AnimState::Walk => Self::Walk,
            AnimState::Run => Self::Run,
            AnimState::Sneak => Self::Sneak,
            AnimState::Aim => Self::Aim,
            AnimState::Shoot => Self::Shoot,
            AnimState::Death => Self::Death,
        }
    }
}

impl From<AnimCode> for AnimState {
    fn from(c: AnimCode) -> Self {
        match c {
            AnimCode::Idle => Self::Idle,
            AnimCode::Walk => Self::Walk,
            AnimCode::Run => Self::Run,
            AnimCode::Sneak => Self::Sneak,
            AnimCode::Aim => Self::Aim,
            AnimCode::Shoot => Self::Shoot,
            AnimCode::Death => Self::Death,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GunFamCode {
    #[default]
    Pistol,
    Rifle,
    Bullpup,
    Dmr,
    Sniper,
    Lmg,
    Smg,
    Shotgun,
    Launcher,
}

impl From<GunFam> for GunFamCode {
    fn from(fam: GunFam) -> Self {
        match fam {
            GunFam::Pistol => Self::Pistol,
            GunFam::Rifle => Self::Rifle,
            GunFam::Bullpup => Self::Bullpup,
            GunFam::Dmr => Self::Dmr,
            GunFam::Sniper => Self::Sniper,
            GunFam::Lmg => Self::Lmg,
            GunFam::Smg => Self::Smg,
            GunFam::Shotgun => Self::Shotgun,
            GunFam::Launcher => Self::Launcher,
        }
    }
}

impl From<GunFamCode> for GunFam {
    fn from(code: GunFamCode) -> Self {
        match code {
            GunFamCode::Pistol => Self::Pistol,
            GunFamCode::Rifle => Self::Rifle,
            GunFamCode::Bullpup => Self::Bullpup,
            GunFamCode::Dmr => Self::Dmr,
            GunFamCode::Sniper => Self::Sniper,
            GunFamCode::Lmg => Self::Lmg,
            GunFamCode::Smg => Self::Smg,
            GunFamCode::Shotgun => Self::Shotgun,
            GunFamCode::Launcher => Self::Launcher,
        }
    }
}

pub fn sanitize_label(raw: &str, max_chars: usize, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerAppearance {
    pub name: String,
    pub role_id: String,
    pub female: bool,
    pub gun: String,
    pub helmet: String,
    pub vest: String,
}

impl Default for PlayerAppearance {
    fn default() -> Self {
        Self {
            name: "Survivor".to_owned(),
            role_id: "office".to_owned(),
            female: false,
            gun: String::new(),
            helmet: String::new(),
            vest: String::new(),
        }
    }
}

impl PlayerAppearance {
    pub fn sanitized(self) -> Self {
        Self {
            name: sanitize_label(&self.name, 24, "Survivor"),
            role_id: crate::roles::role_by_id(Some(&self.role_id)).id.to_owned(),
            female: self.female,
            gun: sanitize_label(&self.gun, 20, ""),
            helmet: sanitize_label(&self.helmet, 20, ""),
            vest: sanitize_label(&self.vest, 20, ""),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerPose {
    #[serde(rename = "p")]
    pub pos: [f32; 2],
    #[serde(rename = "y")]
    pub yaw: f32,
    #[serde(rename = "s")]
    pub speed: f32,
    #[serde(rename = "a")]
    pub anim: AnimCode,
    #[serde(rename = "h")]
    pub hp: f32,
    #[serde(rename = "i")]
    pub infection: f32,
    #[serde(rename = "k")]
    pub sneaking: bool,
}

impl Default for PlayerPose {
    fn default() -> Self {
        Self {
            pos: [0.0, 0.0],
            yaw: 0.0,
            speed: 0.0,
            anim: AnimCode::Idle,
            hp: 100.0,
            infection: 0.0,
            sneaking: false,
        }
    }
}

impl PlayerPose {
    pub fn is_valid(&self) -> bool {
        self.pos[0].is_finite()
            && self.pos[1].is_finite()
            && self.pos[0].abs() <= 10_000.0
            && self.pos[1].abs() <= 10_000.0
            && self.yaw.is_finite()
            && self.speed.is_finite()
            && (0.0..=50.0).contains(&self.speed)
            && self.hp.is_finite()
            && (0.0..=500.0).contains(&self.hp)
            && self.infection.is_finite()
            && (0.0..=100.0).contains(&self.infection)
    }

    pub fn lerp(self, to: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let diff = (to.yaw - self.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        Self {
            pos: [
                self.pos[0] + (to.pos[0] - self.pos[0]) * t,
                self.pos[1] + (to.pos[1] - self.pos[1]) * t,
            ],
            yaw: self.yaw + diff * t,
            speed: self.speed + (to.speed - self.speed) * t,
            anim: to.anim,
            hp: to.hp,
            infection: to.infection,
            sneaking: to.sneaking,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PeerProfile {
    pub peer: PeerId,
    pub appearance: PlayerAppearance,
    pub pose: PlayerPose,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotEntry {
    #[serde(rename = "id")]
    pub peer: PeerId,
    #[serde(flatten)]
    pub pose: PlayerPose,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RejectReason {
    VersionMismatch,
    RoomFull,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LeaveReason {
    Disconnected,
    Timeout,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientMessage {
    Hello {
        protocol_version: u16,
        world_id: String,
        world_revision: u32,
        appearance: PlayerAppearance,
    },
    InputState {
        pose: PlayerPose,
    },
    UpdateAppearance(PlayerAppearance),
    SetDoor {
        building_id: u32,
        open: bool,
        barricaded: bool,
    },
    FireShot {
        origin: [f32; 3],
        fam: GunFamCode,
    },
    PlayerDamageRequest {
        target: PeerId,
        dmg: f32,
        bleed: bool,
    },
    Ping(u64),
    Disconnect,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    Welcome {
        assigned_peer: PeerId,
        room_name: String,
        rules: RoomRules,
        door_total_chunks: u16,
    },
    Rejected {
        reason: RejectReason,
    },
    PeerJoined(PeerProfile),
    PeerLeft {
        peer: PeerId,
        reason: LeaveReason,
    },
    PeerAppearance {
        peer: PeerId,
        appearance: PlayerAppearance,
    },
    RulesUpdated(RoomRules),
    WorldSnapshot {
        tick: u32,
        entries: Vec<SnapshotEntry>,
    },
    DoorSnapshotChunk {
        index: u16,
        total: u16,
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
    ApplyDamage {
        target: PeerId,
        dmg: f32,
        bleed: bool,
    },
    Pong(u64),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LanBeacon {
    pub protocol_version: u16,
    pub world_id: String,
    pub world_revision: u32,
    pub room_name: String,
    pub game_port: u16,
    pub players: u8,
    pub max_players: u8,
    pub friendly_fire: bool,
}

impl Default for LanBeacon {
    fn default() -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            world_id: WORLD_ID.to_owned(),
            world_revision: WORLD_REVISION,
            room_name: "Wanhua LAN".to_owned(),
            game_port: DEFAULT_GAME_PORT,
            players: 1,
            max_players: DEFAULT_LAN_MAX_PLAYERS,
            friendly_fire: false,
        }
    }
}

impl LanBeacon {
    pub fn encode(&self) -> Result<Vec<u8>, CodecError> {
        let mut normalized = self.clone();
        normalized.room_name = sanitize_label(&normalized.room_name, 32, "Wanhua LAN");
        let body = serde_json::to_vec(&normalized).map_err(|_| CodecError::PayloadError)?;
        if 4 + body.len() > MAX_BEACON_BYTES {
            return Err(CodecError::PacketTooLarge);
        }
        let mut out = Vec::with_capacity(4 + body.len());
        out.extend_from_slice(&BEACON_MAGIC);
        out.extend_from_slice(&body);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 4 || bytes.len() > MAX_BEACON_BYTES || bytes[0..4] != BEACON_MAGIC {
            return None;
        }
        let beacon: Self = serde_json::from_slice(&bytes[4..]).ok()?;
        if beacon.protocol_version != PROTOCOL_VERSION
            || beacon.world_id != WORLD_ID
            || beacon.world_revision != WORLD_REVISION
            || beacon.game_port == 0
        {
            return None;
        }
        Some(beacon)
    }
}
