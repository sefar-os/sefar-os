// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A TLS 1.3 client (RFC 8446), without I/O: the caller moves bytes
//! between it and a TCP connection.
//!
//! ```text
//! let mut c = Client::new("example.com", &verifier, random_64_bytes, now)?;
//! loop { send(c.take_output()); c.read(&received)?; if c.is_connected() { break } }
//! c.write(b"GET / ...")?; send(c.take_output());
//! c.read(&received)?; let data = c.take_plaintext();
//! ```
//!
//! What it offers: TLS 1.3 only; AES-128-GCM, AES-256-GCM and
//! ChaCha20-Poly1305; key exchange with X25519 only (a server that wants
//! another group answers with HelloRetryRequest, which is refused); no
//! session resumption, no 0-RTT, no client certificates. The server's
//! certificate chain and its CertificateVerify signature are checked by a
//! [`Verifier`]; there is no way to skip that.

use crate::aead::{self, AesGcm};
use crate::hmac::{self, ct_eq};
use crate::sha2::{Hash, Sha256, Sha384};
use crate::x25519;
use alloc::string::String;
use alloc::vec::Vec;

/// Why a connection failed. Each one ends the connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The server sent something malformed or out of order.
    Protocol(&'static str),
    /// A record did not decrypt (tampered with, or wrong keys).
    BadRecord,
    /// The server's Finished did not match: the handshake was altered.
    BadFinished,
    /// The certificate chain was refused, with the reason.
    Certificate(String),
    /// The signature over the handshake did not verify.
    BadSignature,
    /// The server sent an alert (its description code).
    Alert(u8),
    /// The connection ended without close_notify (data may be cut short).
    Truncated,
    /// Writing after the connection closed.
    Closed,
}

/// Checks the server's certificates (part 3 of ADR 0031 implements it with
/// a root store). `certs[0]` is the server's own certificate.
pub trait Verifier {
    /// Accept the chain for `server_name` at time `now` (Unix seconds), or
    /// say why not. On success, return the server key (SubjectPublicKeyInfo).
    fn verify_chain(
        &self,
        certs: &[Vec<u8>],
        server_name: &str,
        now: u64,
    ) -> Result<Vec<u8>, String>;
    /// Check `sig` (scheme `scheme`, as in TLS) over `msg` with the key.
    fn verify_signature(&self, spki: &[u8], scheme: u16, msg: &[u8], sig: &[u8]) -> bool;
}

// Record content types.
const CHANGE_CIPHER_SPEC: u8 = 20;
const ALERT: u8 = 21;
const HANDSHAKE: u8 = 22;
const APPLICATION_DATA: u8 = 23;

// Handshake message types.
const CLIENT_HELLO: u8 = 1;
const SERVER_HELLO: u8 = 2;
const NEW_SESSION_TICKET: u8 = 4;
const ENCRYPTED_EXTENSIONS: u8 = 8;
const CERTIFICATE: u8 = 11;
const CERTIFICATE_REQUEST: u8 = 13;
const CERTIFICATE_VERIFY: u8 = 15;
const FINISHED: u8 = 20;
const KEY_UPDATE: u8 = 24;

const X25519: u16 = 0x001d;
/// Signature schemes offered, in order of preference.
pub const SIGNATURE_SCHEMES: [u16; 6] = [
    0x0403, // ecdsa_secp256r1_sha256
    0x0503, // ecdsa_secp384r1_sha384
    0x0804, // rsa_pss_rsae_sha256
    0x0805, // rsa_pss_rsae_sha384
    0x0401, // rsa_pkcs1_sha256 (certificates only)
    0x0501, // rsa_pkcs1_sha384 (certificates only)
];
/// The ServerHello random that marks a HelloRetryRequest.
const HRR_RANDOM: [u8; 32] = [
    0xcf, 0x21, 0xad, 0x74, 0xe5, 0x9a, 0x61, 0x11, 0xbe, 0x1d, 0x8c, 0x02, 0x1e, 0x65, 0xb8, 0x91,
    0xc2, 0xa2, 0x11, 0x16, 0x7a, 0xbb, 0x8c, 0x5e, 0x07, 0x9e, 0x09, 0xe2, 0xc8, 0xa8, 0x33, 0x9c,
];
/// The largest plaintext in one record (2^14), and ciphertext (+256).
const MAX_PLAIN: usize = 16384;
const MAX_CIPHER: usize = MAX_PLAIN + 256;

/// A cipher suite: its AEAD and its hash.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Suite {
    Aes128Gcm,
    Aes256Gcm,
    Chacha20,
}

impl Suite {
    fn from_code(c: u16) -> Option<Suite> {
        match c {
            0x1301 => Some(Suite::Aes128Gcm),
            0x1302 => Some(Suite::Aes256Gcm),
            0x1303 => Some(Suite::Chacha20),
            _ => None,
        }
    }
    fn sha384(self) -> bool {
        self == Suite::Aes256Gcm
    }
    fn hash_len(self) -> usize {
        if self.sha384() { 48 } else { 32 }
    }
    fn key_len(self) -> usize {
        if self == Suite::Aes128Gcm { 16 } else { 32 }
    }
    fn hash(self, data: &[u8]) -> Vec<u8> {
        if self.sha384() {
            Sha384::digest(data)
        } else {
            Sha256::digest(data)
        }
    }
    fn hmac(self, key: &[u8], data: &[u8]) -> Vec<u8> {
        if self.sha384() {
            hmac::hmac::<Sha384>(key, data)
        } else {
            hmac::hmac::<Sha256>(key, data)
        }
    }
    fn extract(self, salt: &[u8], ikm: &[u8]) -> Vec<u8> {
        if self.sha384() {
            hmac::extract::<Sha384>(salt, ikm)
        } else {
            hmac::extract::<Sha256>(salt, ikm)
        }
    }
    fn expand_label(self, secret: &[u8], label: &str, ctx: &[u8], len: usize) -> Vec<u8> {
        if self.sha384() {
            hmac::expand_label::<Sha384>(secret, label, ctx, len)
        } else {
            hmac::expand_label::<Sha256>(secret, label, ctx, len)
        }
    }
    /// Derive-Secret(secret, label, messages) with the transcript hash.
    fn derive(self, secret: &[u8], label: &str, transcript_hash: &[u8]) -> Vec<u8> {
        self.expand_label(secret, label, transcript_hash, self.hash_len())
    }
}

/// One direction's record protection.
struct Keys {
    suite: Suite,
    secret: Vec<u8>,
    aead: Aead,
    iv: [u8; 12],
    seq: u64,
}

enum Aead {
    Gcm(AesGcm),
    Chacha([u8; 32]),
}

impl Keys {
    fn new(suite: Suite, secret: Vec<u8>) -> Keys {
        let key = suite.expand_label(&secret, "key", &[], suite.key_len());
        let iv: [u8; 12] = suite
            .expand_label(&secret, "iv", &[], 12)
            .try_into()
            .unwrap();
        let aead = match suite {
            Suite::Chacha20 => Aead::Chacha(key[..].try_into().unwrap()),
            _ => Aead::Gcm(AesGcm::new(&key).unwrap()),
        };
        Keys {
            suite,
            secret,
            aead,
            iv,
            seq: 0,
        }
    }

    /// The next traffic secret (KeyUpdate).
    fn update(&self) -> Keys {
        let s = self
            .suite
            .expand_label(&self.secret, "traffic upd", &[], self.suite.hash_len());
        Keys::new(self.suite, s)
    }

    fn nonce(&mut self) -> [u8; 12] {
        let mut n = self.iv;
        for (i, b) in self.seq.to_be_bytes().iter().enumerate() {
            n[4 + i] ^= b;
        }
        self.seq += 1;
        n
    }

    /// Encrypt one record of `kind` with `data`.
    fn seal(&mut self, kind: u8, data: &[u8]) -> Vec<u8> {
        let mut body = Vec::with_capacity(data.len() + 1 + 16);
        body.extend_from_slice(data);
        body.push(kind);
        let len = body.len() + 16;
        let hdr = [APPLICATION_DATA, 3, 3, (len >> 8) as u8, len as u8];
        let nonce = self.nonce();
        let tag = match &self.aead {
            Aead::Gcm(g) => g.seal(&nonce, &hdr, &mut body),
            Aead::Chacha(k) => aead::chacha20_poly1305_seal(k, &nonce, &hdr, &mut body),
        };
        let mut rec = Vec::with_capacity(5 + len);
        rec.extend_from_slice(&hdr);
        rec.extend_from_slice(&body);
        rec.extend_from_slice(&tag);
        rec
    }

    /// Decrypt one record (header `hdr`, body with tag) into (type, data).
    fn open(&mut self, hdr: &[u8], body: &[u8]) -> Result<(u8, Vec<u8>), Error> {
        if body.len() < 17 {
            return Err(Error::BadRecord);
        }
        let (ct, tag) = body.split_at(body.len() - 16);
        let mut data = ct.to_vec();
        let nonce = self.nonce();
        let ok = match &self.aead {
            Aead::Gcm(g) => g.open(&nonce, hdr, &mut data, tag),
            Aead::Chacha(k) => aead::chacha20_poly1305_open(k, &nonce, hdr, &mut data, tag),
        };
        ok.map_err(|_| Error::BadRecord)?;
        // The real type is the last non-zero byte (zeros are padding).
        let end = data
            .iter()
            .rposition(|&b| b != 0)
            .ok_or(Error::Protocol("record with no type"))?;
        let kind = data[end];
        data.truncate(end);
        if data.len() > MAX_PLAIN {
            return Err(Error::Protocol("record too long"));
        }
        Ok((kind, data))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// Waiting for ServerHello.
    Hello,
    EncryptedExtensions,
    Certificate,
    CertificateVerify,
    Finished,
    Connected,
    Closed,
}

/// A TLS 1.3 client connection.
pub struct Client<'v> {
    verifier: &'v dyn Verifier,
    name: String,
    now: u64,
    state: State,
    secret_key: [u8; 32],
    session_id: [u8; 32],
    suite: Option<Suite>,
    /// The handshake messages so far (hashed when a secret needs them).
    transcript: Vec<u8>,
    /// Bytes received and not yet made into records.
    inbox: Vec<u8>,
    /// Handshake bytes not yet made into messages (they may span records).
    hs_buf: Vec<u8>,
    out: Vec<u8>,
    plain: Vec<u8>,
    read_keys: Option<Keys>,
    write_keys: Option<Keys>,
    hs_secret: Vec<u8>,
    server_hs: Vec<u8>,
    client_hs: Vec<u8>,
    certs: Vec<Vec<u8>>,
    spki: Vec<u8>,
    alpn: Option<Vec<u8>>,
    error: Option<Error>,
}

/// Append a 1-, 2- or 3-byte length then the bytes.
fn put(v: &mut Vec<u8>, len_bytes: usize, data: &[u8]) {
    let n = data.len();
    for i in (0..len_bytes).rev() {
        v.push((n >> (8 * i)) as u8);
    }
    v.extend_from_slice(data);
}

/// A reader over a message, failing on any overrun.
struct Rd<'a>(&'a [u8]);

impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.0.len() < n {
            return Err(Error::Protocol("message too short"));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u24(&mut self) -> Result<usize, Error> {
        let b = self.take(3)?;
        Ok((b[0] as usize) << 16 | (b[1] as usize) << 8 | b[2] as usize)
    }
    fn vec(&mut self, len_bytes: usize) -> Result<&'a [u8], Error> {
        let n = match len_bytes {
            1 => self.u8()? as usize,
            2 => self.u16()? as usize,
            _ => self.u24()?,
        };
        self.take(n)
    }
    fn done(&self) -> Result<(), Error> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Error::Protocol("trailing bytes"))
        }
    }
}

impl<'v> Client<'v> {
    /// Start a connection to `server_name`. `random` must be 64 fresh
    /// random bytes (the key-exchange secret and the session id); `now` is
    /// the time certificates are checked against (Unix seconds).
    pub fn new(
        server_name: &str,
        verifier: &'v dyn Verifier,
        random: [u8; 64],
        now: u64,
    ) -> Client<'v> {
        let mut c = Client {
            verifier,
            name: server_name.into(),
            now,
            state: State::Hello,
            secret_key: random[..32].try_into().unwrap(),
            session_id: random[32..].try_into().unwrap(),
            suite: None,
            transcript: Vec::new(),
            inbox: Vec::new(),
            hs_buf: Vec::new(),
            out: Vec::new(),
            plain: Vec::new(),
            read_keys: None,
            write_keys: None,
            hs_secret: Vec::new(),
            server_hs: Vec::new(),
            client_hs: Vec::new(),
            certs: Vec::new(),
            spki: Vec::new(),
            alpn: None,
            error: None,
        };
        let hello = c.client_hello();
        c.transcript.extend_from_slice(&hello);
        // The hello goes in a plaintext record (legacy version 1.0 there).
        c.out
            .extend_from_slice(&[HANDSHAKE, 3, 1, (hello.len() >> 8) as u8, hello.len() as u8]);
        c.out.extend_from_slice(&hello);
        c
    }

    fn client_hello(&self) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&[3, 3]);
        // The client random: from the secret, so no second random source is
        // needed (it is public and only has to be unpredictable).
        b.extend_from_slice(&Sha256::digest(
            &[&self.session_id[..], b"client random"].concat(),
        ));
        put(&mut b, 1, &self.session_id);
        // ChaCha20-Poly1305 first: AES here is a table lookup, which is not
        // constant time (aead.rs).
        put(&mut b, 2, &[0x13, 0x03, 0x13, 0x01, 0x13, 0x02]);
        put(&mut b, 1, &[0]);
        let mut ext = Vec::new();
        let mut add = |kind: u16, data: &[u8]| {
            ext.extend_from_slice(&kind.to_be_bytes());
            put(&mut ext, 2, data);
        };
        // server_name
        let mut sni = Vec::new();
        sni.push(0);
        put(&mut sni, 2, self.name.as_bytes());
        let mut list = Vec::new();
        put(&mut list, 2, &sni);
        add(0, &list);
        // supported_groups
        let mut g = Vec::new();
        put(&mut g, 2, &X25519.to_be_bytes());
        add(10, &g);
        // signature_algorithms
        let schemes: Vec<u8> = SIGNATURE_SCHEMES
            .iter()
            .flat_map(|s| s.to_be_bytes())
            .collect();
        let mut sa = Vec::new();
        put(&mut sa, 2, &schemes);
        add(13, &sa);
        // application_layer_protocol_negotiation: http/1.1
        let mut proto = Vec::new();
        put(&mut proto, 1, b"http/1.1");
        let mut alpn = Vec::new();
        put(&mut alpn, 2, &proto);
        add(16, &alpn);
        // supported_versions: TLS 1.3 only
        add(43, &[2, 3, 4]);
        // key_share: X25519
        let mut share = Vec::new();
        share.extend_from_slice(&X25519.to_be_bytes());
        put(&mut share, 2, &x25519::public_key(&self.secret_key));
        let mut ks = Vec::new();
        put(&mut ks, 2, &share);
        add(51, &ks);
        put(&mut b, 2, &ext);
        let mut msg = Vec::new();
        msg.push(CLIENT_HELLO);
        put(&mut msg, 3, &b);
        msg
    }

    /// Bytes to send to the server now.
    pub fn take_output(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.out)
    }

    /// Decrypted application data received so far.
    pub fn take_plaintext(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.plain)
    }

    pub fn is_connected(&self) -> bool {
        self.state == State::Connected
    }

    /// The server closed the connection properly (close_notify).
    pub fn is_closed(&self) -> bool {
        self.state == State::Closed
    }

    /// The protocol the server chose with ALPN, if any.
    pub fn alpn(&self) -> Option<&[u8]> {
        self.alpn.as_deref()
    }

    /// The suite in use.
    pub fn suite(&self) -> Option<Suite> {
        self.suite
    }

    /// Queue application data to send (after the handshake).
    pub fn write(&mut self, data: &[u8]) -> Result<(), Error> {
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        if self.state != State::Connected {
            return Err(Error::Closed);
        }
        let keys = self.write_keys.as_mut().ok_or(Error::Closed)?;
        for chunk in data.chunks(MAX_PLAIN) {
            let rec = keys.seal(APPLICATION_DATA, chunk);
            self.out.extend_from_slice(&rec);
        }
        Ok(())
    }

    /// Say goodbye (close_notify); then the caller may close the socket.
    pub fn close(&mut self) {
        if let Some(k) = self.write_keys.as_mut() {
            let rec = k.seal(ALERT, &[1, 0]);
            self.out.extend_from_slice(&rec);
        }
    }

    /// The TCP connection ended: fine after close_notify, else an error
    /// (an attacker could cut a response short).
    pub fn eof(&mut self) -> Result<(), Error> {
        if self.state == State::Closed {
            Ok(())
        } else {
            Err(Error::Truncated)
        }
    }

    /// Feed bytes received from the server.
    pub fn read(&mut self, data: &[u8]) -> Result<(), Error> {
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        self.inbox.extend_from_slice(data);
        let r = self.process();
        if let Err(e) = &r {
            self.error = Some(e.clone());
            // Tell the server why, when we have keys to say it with.
            let desc = match e {
                Error::BadRecord => 20,
                Error::BadFinished | Error::BadSignature => 51,
                Error::Certificate(_) => 42,
                _ => 50,
            };
            if let Some(k) = self.write_keys.as_mut() {
                let rec = k.seal(ALERT, &[2, desc]);
                self.out.extend_from_slice(&rec);
            }
        }
        r
    }

    fn process(&mut self) -> Result<(), Error> {
        while self.inbox.len() >= 5 && self.state != State::Closed {
            let len = (self.inbox[3] as usize) << 8 | self.inbox[4] as usize;
            if len > MAX_CIPHER {
                return Err(Error::Protocol("record too long"));
            }
            if self.inbox.len() < 5 + len {
                break;
            }
            let rec: Vec<u8> = self.inbox.drain(..5 + len).collect();
            let (hdr, body) = rec.split_at(5);
            let (kind, data) = match (hdr[0], self.read_keys.as_mut()) {
                // A compatibility ChangeCipherSpec is ignored (once, before
                // encryption is on: RFC 8446 D.4).
                (CHANGE_CIPHER_SPEC, _) => {
                    if body != [1] || self.state == State::Connected {
                        return Err(Error::Protocol("unexpected ChangeCipherSpec"));
                    }
                    continue;
                }
                (APPLICATION_DATA, Some(k)) => k.open(hdr, body)?,
                (APPLICATION_DATA, None) => {
                    return Err(Error::Protocol("encrypted record too early"));
                }
                (t, None) => (t, body.to_vec()),
                (_, Some(_)) => {
                    return Err(Error::Protocol(
                        "plaintext record after the handshake began",
                    ));
                }
            };
            match kind {
                HANDSHAKE => {
                    if data.is_empty() {
                        return Err(Error::Protocol("empty handshake record"));
                    }
                    self.hs_buf.extend_from_slice(&data);
                    self.handshake_messages()?;
                }
                ALERT => {
                    if data.len() != 2 {
                        return Err(Error::Protocol("bad alert"));
                    }
                    if data[1] == 0 {
                        self.state = State::Closed; // close_notify
                    } else {
                        return Err(Error::Alert(data[1]));
                    }
                }
                APPLICATION_DATA => {
                    if self.state != State::Connected {
                        return Err(Error::Protocol("data before the handshake finished"));
                    }
                    self.plain.extend_from_slice(&data);
                }
                _ => return Err(Error::Protocol("unknown record type")),
            }
        }
        Ok(())
    }

    /// Take whole handshake messages out of `hs_buf`.
    fn handshake_messages(&mut self) -> Result<(), Error> {
        while self.hs_buf.len() >= 4 {
            let len = (self.hs_buf[1] as usize) << 16
                | (self.hs_buf[2] as usize) << 8
                | self.hs_buf[3] as usize;
            if len > 1 << 17 {
                return Err(Error::Protocol("handshake message too long"));
            }
            if self.hs_buf.len() < 4 + len {
                break;
            }
            let msg: Vec<u8> = self.hs_buf.drain(..4 + len).collect();
            let key_change = self.handshake(&msg)?;
            // Keys change at a message boundary: the rest of the record
            // must not carry more (RFC 8446 5.1).
            if key_change && !self.hs_buf.is_empty() {
                return Err(Error::Protocol("handshake data across a key change"));
            }
        }
        Ok(())
    }

    fn transcript_hash(&self) -> Vec<u8> {
        self.suite.unwrap().hash(&self.transcript)
    }

    /// Handle one handshake message. Returns true if read keys changed.
    fn handshake(&mut self, msg: &[u8]) -> Result<bool, Error> {
        let kind = msg[0];
        let mut r = Rd(&msg[4..]);
        match (self.state, kind) {
            (State::Hello, SERVER_HELLO) => {
                self.server_hello(&mut r)?;
                self.transcript.extend_from_slice(msg);
                self.handshake_keys()?;
                self.state = State::EncryptedExtensions;
                Ok(true)
            }
            (State::EncryptedExtensions, ENCRYPTED_EXTENSIONS) => {
                let mut ext = Rd(r.vec(2)?);
                r.done()?;
                while !ext.0.is_empty() {
                    let t = ext.u16()?;
                    let d = ext.vec(2)?;
                    if t == 16 {
                        let mut a = Rd(d);
                        let mut list = Rd(a.vec(2)?);
                        let p = list.vec(1)?;
                        if p != b"http/1.1" {
                            return Err(Error::Protocol("server chose a protocol not offered"));
                        }
                        self.alpn = Some(p.to_vec());
                    }
                }
                self.transcript.extend_from_slice(msg);
                self.state = State::Certificate;
                Ok(false)
            }
            (State::Certificate, CERTIFICATE_REQUEST) => {
                Err(Error::Protocol("the server asks for a client certificate"))
            }
            (State::Certificate, CERTIFICATE) => {
                let ctx = r.vec(1)?;
                if !ctx.is_empty() {
                    return Err(Error::Protocol("certificate request context"));
                }
                let mut list = Rd(r.vec(3)?);
                r.done()?;
                let mut certs = Vec::new();
                while !list.0.is_empty() {
                    certs.push(list.vec(3)?.to_vec());
                    list.vec(2)?; // per-certificate extensions (OCSP, SCT): ignored
                }
                if certs.is_empty() {
                    return Err(Error::Protocol("no certificate"));
                }
                self.spki = self
                    .verifier
                    .verify_chain(&certs, &self.name, self.now)
                    .map_err(Error::Certificate)?;
                self.certs = certs;
                self.transcript.extend_from_slice(msg);
                self.state = State::CertificateVerify;
                Ok(false)
            }
            (State::CertificateVerify, CERTIFICATE_VERIFY) => {
                let scheme = r.u16()?;
                let sig = r.vec(2)?;
                r.done()?;
                // PKCS#1 v1.5 is not allowed here, only in certificates.
                if !SIGNATURE_SCHEMES[..4].contains(&scheme) {
                    return Err(Error::Protocol("signature scheme not offered"));
                }
                let mut content = alloc::vec![0x20u8; 64];
                content.extend_from_slice(b"TLS 1.3, server CertificateVerify\0");
                content.extend_from_slice(&self.transcript_hash());
                if !self
                    .verifier
                    .verify_signature(&self.spki, scheme, &content, sig)
                {
                    return Err(Error::BadSignature);
                }
                self.transcript.extend_from_slice(msg);
                self.state = State::Finished;
                Ok(false)
            }
            (State::Finished, FINISHED) => {
                let suite = self.suite.unwrap();
                let fk = suite.expand_label(&self.server_hs, "finished", &[], suite.hash_len());
                let want = suite.hmac(&fk, &self.transcript_hash());
                if !ct_eq(r.0, &want) {
                    return Err(Error::BadFinished);
                }
                self.transcript.extend_from_slice(msg);
                self.finish()?;
                Ok(true)
            }
            (State::Connected, NEW_SESSION_TICKET) => Ok(false), // no resumption
            (State::Connected, KEY_UPDATE) => {
                let request = r.u8()?;
                r.done()?;
                if request > 1 {
                    return Err(Error::Protocol("bad KeyUpdate"));
                }
                let next = self.read_keys.as_ref().unwrap().update();
                self.read_keys = Some(next);
                if request == 1 {
                    let w = self.write_keys.as_mut().unwrap();
                    let rec = w.seal(HANDSHAKE, &[KEY_UPDATE, 0, 0, 1, 0]);
                    self.out.extend_from_slice(&rec);
                    let next = w.update();
                    self.write_keys = Some(next);
                }
                Ok(true)
            }
            _ => Err(Error::Protocol("unexpected handshake message")),
        }
    }

    fn server_hello(&mut self, r: &mut Rd) -> Result<(), Error> {
        if r.u16()? != 0x0303 {
            return Err(Error::Protocol("ServerHello version"));
        }
        let random = r.take(32)?;
        if random == HRR_RANDOM {
            return Err(Error::Protocol(
                "the server wants a key exchange other than X25519",
            ));
        }
        if r.vec(1)? != self.session_id {
            return Err(Error::Protocol("session id not echoed"));
        }
        let suite =
            Suite::from_code(r.u16()?).ok_or(Error::Protocol("cipher suite not offered"))?;
        if r.u8()? != 0 {
            return Err(Error::Protocol("compression"));
        }
        let mut ext = Rd(r.vec(2)?);
        r.done()?;
        let (mut version, mut share) = (false, None);
        while !ext.0.is_empty() {
            let t = ext.u16()?;
            let mut d = Rd(ext.vec(2)?);
            match t {
                43 => {
                    version = d.u16()? == 0x0304;
                    d.done()?;
                }
                51 => {
                    if d.u16()? != X25519 {
                        return Err(Error::Protocol("key share group"));
                    }
                    let k = d.vec(2)?;
                    d.done()?;
                    share = Some(
                        <[u8; 32]>::try_from(k).map_err(|_| Error::Protocol("key share size"))?,
                    );
                }
                _ => {}
            }
        }
        if !version {
            // A server that does not speak TLS 1.3 (or a downgrade).
            return Err(Error::Protocol("the server does not use TLS 1.3"));
        }
        let share = share.ok_or(Error::Protocol("no key share"))?;
        let shared = x25519::x25519(&self.secret_key, &share);
        if shared.iter().all(|&b| b == 0) {
            return Err(Error::Protocol("bad key share"));
        }
        self.suite = Some(suite);
        self.hs_secret = shared.to_vec(); // held only until handshake_keys
        Ok(())
    }

    /// The handshake traffic keys (RFC 8446 7.1).
    fn handshake_keys(&mut self) -> Result<(), Error> {
        let s = self.suite.unwrap();
        let zeros = alloc::vec![0u8; s.hash_len()];
        let early = s.extract(&zeros, &zeros);
        let derived = s.derive(&early, "derived", &s.hash(&[]));
        let hs = s.extract(&derived, &self.hs_secret);
        let th = self.transcript_hash();
        self.client_hs = s.derive(&hs, "c hs traffic", &th);
        self.server_hs = s.derive(&hs, "s hs traffic", &th);
        self.hs_secret = hs;
        self.read_keys = Some(Keys::new(s, self.server_hs.clone()));
        Ok(())
    }

    /// After the server's Finished: our Finished, then application keys.
    fn finish(&mut self) -> Result<(), Error> {
        let s = self.suite.unwrap();
        let zeros = alloc::vec![0u8; s.hash_len()];
        let derived = s.derive(&self.hs_secret, "derived", &s.hash(&[]));
        let master = s.extract(&derived, &zeros);
        let th = self.transcript_hash();
        let client_ap = s.derive(&master, "c ap traffic", &th);
        let server_ap = s.derive(&master, "s ap traffic", &th);
        // Client Finished, over the transcript up to the server's Finished.
        let fk = s.expand_label(&self.client_hs, "finished", &[], s.hash_len());
        let verify = s.hmac(&fk, &th);
        let mut msg = alloc::vec![FINISHED];
        put(&mut msg, 3, &verify);
        let mut hs_keys = Keys::new(s, self.client_hs.clone());
        // A ChangeCipherSpec first, for middleboxes (RFC 8446 D.4).
        self.out
            .extend_from_slice(&[CHANGE_CIPHER_SPEC, 3, 3, 0, 1, 1]);
        let rec = hs_keys.seal(HANDSHAKE, &msg);
        self.out.extend_from_slice(&rec);
        self.read_keys = Some(Keys::new(s, server_ap));
        self.write_keys = Some(Keys::new(s, client_ap));
        self.hs_secret.clear();
        self.state = State::Connected;
        Ok(())
    }

    /// The server's certificates (its own first), once received.
    pub fn certificates(&self) -> &[Vec<u8>] {
        &self.certs
    }
}
