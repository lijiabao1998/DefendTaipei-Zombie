//! Non-blocking UDP transport with reliable retransmission, 32-bit ACK window,
//! stale-unreliable filtering, keepalive timeouts, and LAN UDP discovery.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use serde::{Serialize, de::DeserializeOwned};

use super::protocol::{
    ChannelKind, CodecError, LanBeacon, MAX_BEACON_BYTES, MAX_PACKET_BYTES, PROTOCOL_MAGIC,
    PROTOCOL_VERSION, PacketHeader, decode_frame, encode_frame, sanitize_label,
};

const RETRANSMIT_INTERVAL: Duration = Duration::from_millis(120);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(2);
const PEER_TIMEOUT: Duration = Duration::from_secs(10);
const BEACON_INTERVAL: Duration = Duration::from_secs(1);
const DISCOVERY_TTL: Duration = Duration::from_secs(4);
const MAX_DRAIN_PER_TICK: usize = 128;

struct PendingReliable {
    bytes: Vec<u8>,
    last_sent: Instant,
}

pub struct PeerLink {
    next_reliable_seq: u32,
    next_unreliable_seq: u32,
    remote_reliable_ack: u32,
    remote_unreliable_seq: u32,
    received_reliable: BTreeSet<u32>,
    pending_reliable: BTreeMap<u32, PendingReliable>,
    needs_ack: bool,
    last_heard: Instant,
    last_sent: Instant,
}

impl PeerLink {
    pub fn new(now: Instant) -> Self {
        Self {
            next_reliable_seq: 1,
            next_unreliable_seq: 1,
            remote_reliable_ack: 0,
            remote_unreliable_seq: 0,
            received_reliable: BTreeSet::new(),
            pending_reliable: BTreeMap::new(),
            needs_ack: false,
            last_heard: now,
            last_sent: now,
        }
    }

    pub fn pending_reliable_count(&self) -> usize {
        self.pending_reliable.len()
    }

    fn ack_window(&self) -> (u32, u32) {
        let ack = self.remote_reliable_ack;
        if ack == 0 {
            return (0, 0);
        }
        let mut bits = 0u32;
        for offset in 0..32u32 {
            if let Some(seq) = ack.checked_sub(offset)
                && seq > 0
                && self.received_reliable.contains(&seq)
            {
                bits |= 1u32 << offset;
            }
        }
        (ack, bits)
    }

    fn apply_remote_ack(&mut self, ack: u32, ack_bits: u32) {
        if ack == 0 {
            return;
        }
        self.pending_reliable.retain(|&seq, _| {
            let Some(diff) = ack.checked_sub(seq) else {
                return true;
            };
            !(diff < 32 && (ack_bits & (1u32 << diff)) != 0)
        });
    }

    /// Processes an incoming header. Returns `true` if the payload should be delivered
    /// to higher layers (not a duplicate reliable packet or stale unreliable packet).
    fn receive_header(&mut self, header: PacketHeader, now: Instant) -> bool {
        self.last_heard = now;
        self.apply_remote_ack(header.ack, header.ack_bits);
        match header.channel {
            ChannelKind::AckOnly => false,
            ChannelKind::Unreliable => {
                if header.seq == 0 || header.seq <= self.remote_unreliable_seq {
                    return false;
                }
                self.remote_unreliable_seq = header.seq;
                true
            }
            ChannelKind::Reliable => {
                if header.seq == 0 {
                    return false;
                }
                self.needs_ack = true;
                if self.received_reliable.contains(&header.seq) {
                    return false;
                }
                self.received_reliable.insert(header.seq);
                if header.seq > self.remote_reliable_ack {
                    self.remote_reliable_ack = header.seq;
                }
                let prune_before = self.remote_reliable_ack.saturating_sub(256);
                self.received_reliable.retain(|&s| s >= prune_before);
                true
            }
        }
    }

    fn build_header(&mut self, channel: ChannelKind) -> PacketHeader {
        let (ack, ack_bits) = self.ack_window();
        let seq = match channel {
            ChannelKind::Reliable => {
                let s = self.next_reliable_seq;
                self.next_reliable_seq = self.next_reliable_seq.wrapping_add(1).max(1);
                s
            }
            ChannelKind::Unreliable => {
                let s = self.next_unreliable_seq;
                self.next_unreliable_seq = self.next_unreliable_seq.wrapping_add(1).max(1);
                s
            }
            ChannelKind::AckOnly => 0,
        };
        PacketHeader {
            magic: PROTOCOL_MAGIC,
            protocol_version: PROTOCOL_VERSION,
            channel,
            flags: 0,
            seq,
            ack,
            ack_bits,
        }
    }
}

pub struct UdpEndpoint {
    socket: UdpSocket,
    links: HashMap<SocketAddr, PeerLink>,
}

impl UdpEndpoint {
    pub fn bind(addr: SocketAddr) -> std::io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            links: HashMap::new(),
        })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    pub fn remove_peer(&mut self, addr: SocketAddr) {
        self.links.remove(&addr);
    }

    pub fn pending_reliable(&self, addr: SocketAddr) -> usize {
        self.links
            .get(&addr)
            .map_or(0, PeerLink::pending_reliable_count)
    }

    pub fn send_unreliable<T: Serialize>(
        &mut self,
        to: SocketAddr,
        msg: &T,
        now: Instant,
    ) -> Result<(), CodecError> {
        let link = self.links.entry(to).or_insert_with(|| PeerLink::new(now));
        let header = link.build_header(ChannelKind::Unreliable);
        let bytes = encode_frame(header, msg)?;
        let _ = self.socket.send_to(&bytes, to);
        link.needs_ack = false;
        link.last_sent = now;
        Ok(())
    }

    pub fn send_reliable<T: Serialize>(
        &mut self,
        to: SocketAddr,
        msg: &T,
        now: Instant,
    ) -> Result<(), CodecError> {
        let link = self.links.entry(to).or_insert_with(|| PeerLink::new(now));
        let header = link.build_header(ChannelKind::Reliable);
        let bytes = encode_frame(header, msg)?;
        let _ = self.socket.send_to(&bytes, to);
        link.needs_ack = false;
        link.last_sent = now;
        link.pending_reliable.insert(
            header.seq,
            PendingReliable {
                bytes,
                last_sent: now,
            },
        );
        Ok(())
    }

    /// Drains pending datagrams (`<= MAX_DRAIN_PER_TICK`) and returns decoded messages.
    pub fn poll_recv<T: DeserializeOwned>(&mut self, now: Instant) -> Vec<(SocketAddr, T)> {
        let mut out = Vec::new();
        let mut buf = [0u8; MAX_PACKET_BYTES + 64];
        for _ in 0..MAX_DRAIN_PER_TICK {
            match self.socket.recv_from(&mut buf) {
                Ok((len, src)) => {
                    let Ok((header, payload)) = decode_frame::<T>(&buf[..len]) else {
                        continue;
                    };
                    let link = self.links.entry(src).or_insert_with(|| PeerLink::new(now));
                    let deliver = link.receive_header(header, now);
                    if deliver && let Some(msg) = payload {
                        out.push((src, msg));
                    }
                }
                Err(e)
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::ConnectionReset) =>
                {
                    if e.kind() == ErrorKind::WouldBlock {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        out
    }

    /// Retransmits unacknowledged reliable packets, sends keepalives/ACKs, and returns
    /// addresses that exceeded [`PEER_TIMEOUT`].
    pub fn flush(&mut self, now: Instant) -> Vec<SocketAddr> {
        let mut timed_out = Vec::new();
        for (&addr, link) in &mut self.links {
            if now.duration_since(link.last_heard) >= PEER_TIMEOUT {
                timed_out.push(addr);
                continue;
            }
            let (ack, ack_bits) = link.ack_window();
            let mut sent_any = false;
            for item in link.pending_reliable.values_mut() {
                if now.duration_since(item.last_sent) >= RETRANSMIT_INTERVAL {
                    if item.bytes.len() >= 20 {
                        item.bytes[12..16].copy_from_slice(&ack.to_le_bytes());
                        item.bytes[16..20].copy_from_slice(&ack_bits.to_le_bytes());
                    }
                    let _ = self.socket.send_to(&item.bytes, addr);
                    item.last_sent = now;
                    link.last_sent = now;
                    link.needs_ack = false;
                    sent_any = true;
                }
            }
            if !sent_any
                && (link.needs_ack || now.duration_since(link.last_sent) >= HEARTBEAT_INTERVAL)
            {
                let hdr = PacketHeader {
                    magic: PROTOCOL_MAGIC,
                    protocol_version: PROTOCOL_VERSION,
                    channel: ChannelKind::AckOnly,
                    flags: 0,
                    seq: 0,
                    ack,
                    ack_bits,
                };
                let _ = self.socket.send_to(&hdr.encode(), addr);
                link.needs_ack = false;
                link.last_sent = now;
            }
        }
        for addr in &timed_out {
            self.links.remove(addr);
        }
        timed_out
    }
}

pub struct LanBroadcaster {
    socket: UdpSocket,
    target: SocketAddr,
    last_sent: Option<Instant>,
}

impl LanBroadcaster {
    pub fn new(discovery_port: u16) -> std::io::Result<Self> {
        Self::with_target(SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::BROADCAST,
            discovery_port,
        )))
    }

    pub fn with_target(target: SocketAddr) -> std::io::Result<Self> {
        let socket = UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)))?;
        socket.set_nonblocking(true)?;
        let _ = socket.set_broadcast(true);
        Ok(Self {
            socket,
            target,
            last_sent: None,
        })
    }

    pub fn tick(&mut self, now: Instant, beacon: &LanBeacon) {
        if self
            .last_sent
            .is_some_and(|prev| now.duration_since(prev) < BEACON_INTERVAL)
        {
            return;
        }
        self.last_sent = Some(now);
        if let Ok(bytes) = beacon.encode() {
            let _ = self.socket.send_to(&bytes, self.target);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredRoom {
    pub host_ip: std::net::IpAddr,
    pub game_addr: SocketAddr,
    pub room_name: String,
    pub players: u8,
    pub max_players: u8,
    pub friendly_fire: bool,
    pub last_seen: Instant,
}

pub struct LanBrowser {
    socket: UdpSocket,
    rooms: HashMap<SocketAddr, DiscoveredRoom>,
}

impl LanBrowser {
    pub fn bind(bind_addr: SocketAddr) -> std::io::Result<Self> {
        let socket = UdpSocket::bind(bind_addr)?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            rooms: HashMap::new(),
        })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    pub fn poll(&mut self, now: Instant) -> Vec<DiscoveredRoom> {
        let mut buf = [0u8; MAX_BEACON_BYTES + 32];
        for _ in 0..MAX_DRAIN_PER_TICK {
            match self.socket.recv_from(&mut buf) {
                Ok((len, src)) => {
                    let Some(beacon) = LanBeacon::decode(&buf[..len]) else {
                        continue;
                    };
                    let game_addr = SocketAddr::new(src.ip(), beacon.game_port);
                    self.rooms.insert(
                        game_addr,
                        DiscoveredRoom {
                            host_ip: src.ip(),
                            game_addr,
                            room_name: sanitize_label(&beacon.room_name, 32, "Wanhua LAN"),
                            players: beacon.players,
                            max_players: beacon.max_players,
                            friendly_fire: beacon.friendly_fire,
                            last_seen: now,
                        },
                    );
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        self.rooms
            .retain(|_, room| now.duration_since(room.last_seen) <= DISCOVERY_TTL);
        let mut list: Vec<_> = self.rooms.values().cloned().collect();
        list.sort_by(|a, b| {
            a.room_name
                .cmp(&b.room_name)
                .then(a.game_addr.cmp(&b.game_addr))
        });
        list
    }
}
