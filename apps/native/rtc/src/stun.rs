//! The STUN message format (RFC 8489) as TURN uses it: attributes, XOR
//! addresses, long-term-credential MESSAGE-INTEGRITY and FINGERPRINT.
//! str0m's ICE agent speaks STUN itself; this codec serves only the TURN client.

use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use sha1::Sha1;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

pub const MAGIC: u32 = 0x2112_A442;
pub const HEADER: usize = 20;

pub const ALLOCATE: u16 = 0x003;
pub const REFRESH: u16 = 0x004;
pub const SEND: u16 = 0x006;
pub const DATA: u16 = 0x007;
pub const CREATE_PERMISSION: u16 = 0x008;
pub const CHANNEL_BIND: u16 = 0x009;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Request,
    Indication,
    Success,
    Error,
}

pub mod attr {
    pub const USERNAME: u16 = 0x0006;
    pub const MESSAGE_INTEGRITY: u16 = 0x0008;
    pub const ERROR_CODE: u16 = 0x0009;
    pub const CHANNEL_NUMBER: u16 = 0x000C;
    pub const LIFETIME: u16 = 0x000D;
    pub const XOR_PEER_ADDRESS: u16 = 0x0012;
    pub const DATA: u16 = 0x0013;
    pub const REALM: u16 = 0x0014;
    pub const NONCE: u16 = 0x0015;
    pub const XOR_RELAYED_ADDRESS: u16 = 0x0016;
    pub const REQUESTED_TRANSPORT: u16 = 0x0019;
    pub const XOR_MAPPED_ADDRESS: u16 = 0x0020;
    pub const SOFTWARE: u16 = 0x8022;
    pub const FINGERPRINT: u16 = 0x8028;
}

fn message_type(method: u16, class: Class) -> u16 {
    let class_bits = match class {
        Class::Request => 0x0000,
        Class::Indication => 0x0010,
        Class::Success => 0x0100,
        Class::Error => 0x0110,
    };
    (method & 0x000F) | ((method & 0x0070) << 1) | ((method & 0x0F80) << 2) | class_bits
}

fn split_type(kind: u16) -> (u16, Class) {
    let method = (kind & 0x000F) | ((kind >> 1) & 0x0070) | ((kind >> 2) & 0x0F80);
    let class = match kind & 0x0110 {
        0x0000 => Class::Request,
        0x0010 => Class::Indication,
        0x0100 => Class::Success,
        _ => Class::Error,
    };
    (method, class)
}

/// The long-term credential key: MD5(username ":" realm ":" password).
pub fn long_term_key(username: &str, realm: &str, password: &str) -> [u8; 16] {
    let mut md5 = Md5::new();
    md5.update(username.as_bytes());
    md5.update(b":");
    md5.update(realm.as_bytes());
    md5.update(b":");
    md5.update(password.as_bytes());
    md5.finalize().into()
}

fn hmac_sha1(key: &[u8], parts: &[&[u8]]) -> [u8; 20] {
    let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("HMAC takes any key length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// Builds one message. Attributes are appended in order; `finish` adds
/// MESSAGE-INTEGRITY (when keyed) and FINGERPRINT.
pub struct Builder {
    buf: Vec<u8>,
}

impl Builder {
    pub fn new(method: u16, class: Class, txid: [u8; 12]) -> Self {
        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(&message_type(method, class).to_be_bytes());
        buf.extend_from_slice(&0u16.to_be_bytes());
        buf.extend_from_slice(&MAGIC.to_be_bytes());
        buf.extend_from_slice(&txid);
        Self { buf }
    }

    pub fn attr(&mut self, kind: u16, value: &[u8]) -> &mut Self {
        self.buf.extend_from_slice(&kind.to_be_bytes());
        self.buf
            .extend_from_slice(&(value.len() as u16).to_be_bytes());
        self.buf.extend_from_slice(value);
        while !self.buf.len().is_multiple_of(4) {
            self.buf.push(0);
        }
        self.set_length(self.buf.len() - HEADER);
        self
    }

    pub fn u32(&mut self, kind: u16, value: u32) -> &mut Self {
        self.attr(kind, &value.to_be_bytes())
    }

    pub fn xor_address(&mut self, kind: u16, addr: SocketAddr) -> &mut Self {
        let txid: [u8; 12] = self.buf[8..20].try_into().unwrap();
        self.attr(kind, &xor_address(addr, &txid))
    }

    fn set_length(&mut self, len: usize) {
        self.buf[2..4].copy_from_slice(&(len as u16).to_be_bytes());
    }

    pub fn finish(mut self, key: Option<&[u8]>) -> Vec<u8> {
        if let Some(key) = key {
            // The length covers MESSAGE-INTEGRITY itself while hashing.
            let len = self.buf.len() - HEADER + 24;
            self.set_length(len);
            let mac = hmac_sha1(key, &[&self.buf]);
            self.attr(attr::MESSAGE_INTEGRITY, &mac);
        }
        let len = self.buf.len() - HEADER + 8;
        self.set_length(len);
        let crc = crc32fast::hash(&self.buf) ^ 0x5354_554E;
        self.u32(attr::FINGERPRINT, crc);
        self.buf
    }
}

fn xor_address(addr: SocketAddr, txid: &[u8; 12]) -> Vec<u8> {
    let port = addr.port() ^ (MAGIC >> 16) as u16;
    let mut out = vec![0];
    match addr.ip() {
        IpAddr::V4(ip) => {
            out.push(0x01);
            out.extend_from_slice(&port.to_be_bytes());
            out.extend_from_slice(&(u32::from(ip) ^ MAGIC).to_be_bytes());
        }
        IpAddr::V6(ip) => {
            out.push(0x02);
            out.extend_from_slice(&port.to_be_bytes());
            let mut mask = [0u8; 16];
            mask[..4].copy_from_slice(&MAGIC.to_be_bytes());
            mask[4..].copy_from_slice(txid);
            for (byte, m) in ip.octets().iter().zip(mask) {
                out.push(byte ^ m);
            }
        }
    }
    out
}

/// A parsed message borrowing the datagram.
#[derive(Debug)]
pub struct Message<'a> {
    pub method: u16,
    pub class: Class,
    pub txid: [u8; 12],
    raw: &'a [u8],
    attrs: Vec<(u16, usize, &'a [u8])>,
}

/// Whether a datagram is a STUN message (first two bits zero, magic cookie).
pub fn is_stun(buf: &[u8]) -> bool {
    buf.len() >= HEADER && buf[0] & 0xC0 == 0 && buf[4..8] == MAGIC.to_be_bytes()
}

impl<'a> Message<'a> {
    pub fn parse(buf: &'a [u8]) -> Option<Self> {
        if !is_stun(buf) {
            return None;
        }
        let len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
        if !len.is_multiple_of(4) || HEADER + len > buf.len() {
            return None;
        }
        let raw = &buf[..HEADER + len];
        let (method, class) = split_type(u16::from_be_bytes([buf[0], buf[1]]));
        let mut attrs = Vec::new();
        let mut at = HEADER;
        while at + 4 <= raw.len() {
            let kind = u16::from_be_bytes([raw[at], raw[at + 1]]);
            let size = u16::from_be_bytes([raw[at + 2], raw[at + 3]]) as usize;
            let start = at + 4;
            if start + size > raw.len() {
                return None;
            }
            attrs.push((kind, at, &raw[start..start + size]));
            at = start + size.div_ceil(4) * 4;
        }
        Some(Self {
            method,
            class,
            txid: raw[8..20].try_into().unwrap(),
            raw,
            attrs,
        })
    }

    pub fn get(&self, kind: u16) -> Option<&'a [u8]> {
        self.attrs
            .iter()
            .find(|(k, _, _)| *k == kind)
            .map(|(_, _, v)| *v)
    }

    pub fn text(&self, kind: u16) -> Option<String> {
        self.get(kind)
            .and_then(|v| std::str::from_utf8(v).ok())
            .map(str::to_owned)
    }

    pub fn u32(&self, kind: u16) -> Option<u32> {
        self.get(kind)
            .filter(|v| v.len() == 4)
            .map(|v| u32::from_be_bytes(v.try_into().unwrap()))
    }

    pub fn xor_address(&self, kind: u16) -> Option<SocketAddr> {
        let v = self.get(kind)?;
        if v.len() < 4 {
            return None;
        }
        let port = u16::from_be_bytes([v[2], v[3]]) ^ (MAGIC >> 16) as u16;
        let ip = match (v[1], v.len()) {
            (0x01, 8) => IpAddr::V4(Ipv4Addr::from(
                u32::from_be_bytes(v[4..8].try_into().unwrap()) ^ MAGIC,
            )),
            (0x02, 20) => {
                let mut mask = [0u8; 16];
                mask[..4].copy_from_slice(&MAGIC.to_be_bytes());
                mask[4..].copy_from_slice(&self.txid);
                let mut octets = [0u8; 16];
                for (i, o) in octets.iter_mut().enumerate() {
                    *o = v[4 + i] ^ mask[i];
                }
                IpAddr::V6(Ipv6Addr::from(octets))
            }
            _ => return None,
        };
        Some(SocketAddr::new(ip, port))
    }

    /// ERROR-CODE as (code, reason).
    pub fn error(&self) -> Option<(u16, String)> {
        let v = self.get(attr::ERROR_CODE)?;
        if v.len() < 4 {
            return None;
        }
        let code = u16::from(v[2] & 0x07) * 100 + u16::from(v[3]);
        Some((code, String::from_utf8_lossy(&v[4..]).into_owned()))
    }

    /// Checks MESSAGE-INTEGRITY against `key`. Attributes after it (other than
    /// FINGERPRINT) are ignored, as RFC 8489 requires.
    pub fn verify(&self, key: &[u8]) -> bool {
        let Some(&(_, offset, mac)) = self
            .attrs
            .iter()
            .find(|(k, _, _)| *k == attr::MESSAGE_INTEGRITY)
        else {
            return false;
        };
        if mac.len() != 20 {
            return false;
        }
        let len = ((offset + 24 - HEADER) as u16).to_be_bytes();
        let expected = hmac_sha1(key, &[&self.raw[..2], &len, &self.raw[4..offset]]);
        // Not secret-dependent timing worth defending: the server signs, we check.
        expected == mac
    }

    pub fn fingerprint_ok(&self) -> bool {
        let Some(&(_, offset, value)) = self.attrs.iter().find(|(k, _, _)| *k == attr::FINGERPRINT)
        else {
            return true;
        };
        value.len() == 4
            && crc32fast::hash(&self.raw[..offset]) ^ 0x5354_554E
                == u32::from_be_bytes(value.try_into().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 5769 section 2.1: a request with short-term credentials, keyed by
    // the password directly. Its padding is spaces, not zeros.
    const SAMPLE_REQUEST: [u8; 108] = [
        0x00, 0x01, 0x00, 0x58, 0x21, 0x12, 0xa4, 0x42, 0xb7, 0xe7, 0xa7, 0x01, 0xbc, 0x34, 0xd6,
        0x86, 0xfa, 0x87, 0xdf, 0xae, 0x80, 0x22, 0x00, 0x10, 0x53, 0x54, 0x55, 0x4e, 0x20, 0x74,
        0x65, 0x73, 0x74, 0x20, 0x63, 0x6c, 0x69, 0x65, 0x6e, 0x74, 0x00, 0x24, 0x00, 0x04, 0x6e,
        0x00, 0x01, 0xff, 0x80, 0x29, 0x00, 0x08, 0x93, 0x2f, 0xf9, 0xb1, 0x51, 0x26, 0x3b, 0x36,
        0x00, 0x06, 0x00, 0x09, 0x65, 0x76, 0x74, 0x6a, 0x3a, 0x68, 0x36, 0x76, 0x59, 0x20, 0x20,
        0x20, 0x00, 0x08, 0x00, 0x14, 0x9a, 0xea, 0xa7, 0x0c, 0xbf, 0xd8, 0xcb, 0x56, 0x78, 0x1e,
        0xf2, 0xb5, 0xb2, 0xd3, 0xf2, 0x49, 0xc1, 0xb5, 0x71, 0xa2, 0x80, 0x28, 0x00, 0x04, 0xe5,
        0x7a, 0x3b, 0xcf,
    ];

    #[test]
    fn verifies_rfc5769_sample_request() {
        let message = Message::parse(&SAMPLE_REQUEST).unwrap();
        assert_eq!(message.class, Class::Request);
        assert_eq!(message.method, 0x001);
        assert_eq!(message.text(attr::USERNAME).as_deref(), Some("evtj:h6vY"));
        assert!(message.verify(b"VOkJxbRl1RmTxUk/WvJxBt"));
        assert!(!message.verify(b"VOkJxbRl1RmTxUk/WvJxBT"));
        assert!(message.fingerprint_ok());
        let mut corrupt = SAMPLE_REQUEST;
        corrupt[30] ^= 1;
        assert!(!Message::parse(&corrupt).unwrap().fingerprint_ok());
    }

    #[test]
    fn built_messages_round_trip_types_addresses_and_integrity() {
        let txid = [7u8; 12];
        let key = long_term_key("user", "realm", "pass");
        let v4: SocketAddr = "192.0.2.1:32853".parse().unwrap();
        let v6: SocketAddr = "[2001:db8:1234:5678:11:2233:4455:6677]:32853"
            .parse()
            .unwrap();
        let mut b = Builder::new(CREATE_PERMISSION, Class::Success, txid);
        b.xor_address(attr::XOR_PEER_ADDRESS, v4)
            .xor_address(attr::XOR_RELAYED_ADDRESS, v6)
            .attr(attr::USERNAME, b"user");
        let bytes = b.finish(Some(&key));
        let m = Message::parse(&bytes).unwrap();
        assert_eq!((m.method, m.class), (CREATE_PERMISSION, Class::Success));
        assert_eq!(m.xor_address(attr::XOR_PEER_ADDRESS), Some(v4));
        assert_eq!(m.xor_address(attr::XOR_RELAYED_ADDRESS), Some(v6));
        assert!(m.verify(&key));
        assert!(!m.verify(&long_term_key("user", "realm", "other")));
        assert!(m.fingerprint_ok());
    }

    #[test]
    fn message_types_cover_every_class() {
        for method in [
            ALLOCATE,
            REFRESH,
            SEND,
            DATA,
            CREATE_PERMISSION,
            CHANNEL_BIND,
        ] {
            for class in [
                Class::Request,
                Class::Indication,
                Class::Success,
                Class::Error,
            ] {
                assert_eq!(split_type(message_type(method, class)), (method, class));
            }
        }
        // Allocate error response and Data indication, per RFC 8656.
        assert_eq!(message_type(ALLOCATE, Class::Error), 0x0113);
        assert_eq!(message_type(DATA, Class::Indication), 0x0017);
    }
}
