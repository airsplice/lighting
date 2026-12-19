//! Just enough DTLS 1.2 to stream to a Hue bridge: a client that proves it
//! holds a key the bridge gave it, and then sends.
//!
//! One cipher suite, the one bridges take (a pre-shared key with
//! AES-128-GCM). No handshake message is expected in pieces, as none of a
//! bridge's is long enough to be, and nothing is read once connected but
//! the bridge hanging up.

use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ring::rand::SecureRandom;
use ring::{aead, digest, hmac};

const VERSION: [u8; 2] = [0xfe, 0xfd];
/// TLS_PSK_WITH_AES_128_GCM_SHA256.
const SUITE: [u8; 2] = [0x00, 0xa8];

// Records.
const CHANGE: u8 = 20;
const ALERT: u8 = 21;
const HANDSHAKE: u8 = 22;
const DATA: u8 = 23;

// Handshake messages.
const CLIENT_HELLO: u8 = 1;
const SERVER_HELLO: u8 = 2;
const HELLO_VERIFY: u8 = 3;
const SERVER_KEY_EXCHANGE: u8 = 12;
const SERVER_HELLO_DONE: u8 = 14;
const CLIENT_KEY_EXCHANGE: u8 = 16;
const FINISHED: u8 = 20;

/// How long the whole handshake may take, and how long an answer is waited
/// for before asking again (doubling each time).
const HANDSHAKE_TIME: Duration = Duration::from_secs(6);
const RESEND: Duration = Duration::from_millis(500);
/// The records after the handshake: epoch 1.
const SECURED: u64 = 1 << 48;

/// The TLS 1.2 pseudorandom function, with SHA-256.
fn prf(secret: &[u8], label: &[u8], seed: &[u8], out: &mut [u8]) {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let seed = [label, seed].concat();
    let mut a = hmac::sign(&key, &seed);
    for chunk in out.chunks_mut(32) {
        let mut c = hmac::Context::with_key(&key);
        c.update(a.as_ref());
        c.update(&seed);
        chunk.copy_from_slice(&c.sign().as_ref()[..chunk.len()]);
        a = hmac::sign(&key, a.as_ref());
    }
}

/// A record: its kind, its number (epoch, then count) and what it carries.
fn record(kind: u8, number: u64, body: &[u8]) -> Vec<u8> {
    let mut r = vec![kind, VERSION[0], VERSION[1]];
    r.extend(number.to_be_bytes());
    r.extend((body.len() as u16).to_be_bytes());
    r.extend(body);
    r
}

/// A whole handshake message.
fn message(kind: u8, seq: u16, body: &[u8]) -> Vec<u8> {
    let length = &(body.len() as u32).to_be_bytes()[1..];
    let mut m = vec![kind];
    m.extend(length);
    m.extend(seq.to_be_bytes());
    m.extend([0, 0, 0]);
    m.extend(length);
    m.extend(body);
    m
}

/// The keys for one direction.
struct Half {
    key: aead::LessSafeKey,
    salt: [u8; 4],
}

impl Half {
    fn new(key: &[u8], salt: &[u8]) -> Half {
        let key = aead::UnboundKey::new(&aead::AES_128_GCM, key).expect("a 16 byte key");
        Half { key: aead::LessSafeKey::new(key), salt: salt.try_into().expect("a 4 byte salt") }
    }

    fn nonce(&self, explicit: &[u8]) -> aead::Nonce {
        let mut n = [0; 12];
        n[..4].copy_from_slice(&self.salt);
        n[4..].copy_from_slice(explicit);
        aead::Nonce::assume_unique_for_key(n)
    }

    fn aad(kind: u8, number: u64, length: usize) -> aead::Aad<[u8; 13]> {
        let mut a = [0; 13];
        a[..8].copy_from_slice(&number.to_be_bytes());
        a[8] = kind;
        a[9..11].copy_from_slice(&VERSION);
        a[11..].copy_from_slice(&(length as u16).to_be_bytes());
        aead::Aad::from(a)
    }

    /// A record carrying `plain`, sealed. A number is never used twice.
    fn seal(&self, kind: u8, number: u64, plain: &[u8]) -> Vec<u8> {
        let explicit = number.to_be_bytes();
        let mut sealed = plain.to_vec();
        self.key.seal_in_place_append_tag(self.nonce(&explicit), Self::aad(kind, number, plain.len()), &mut sealed).expect("a record is short");
        record(kind, number, &[&explicit[..], &sealed].concat())
    }

    /// What a sealed record carries, if it was sealed with this key.
    fn open(&self, kind: u8, number: u64, body: &[u8]) -> Option<Vec<u8>> {
        let length = body.len().checked_sub(8 + 16)?;
        let mut sealed = body[8..].to_vec();
        let plain = self.key.open_in_place(self.nonce(&body[..8]), Self::aad(kind, number, length), &mut sealed).ok()?.len();
        sealed.truncate(plain);
        Some(sealed)
    }
}

/// What both ends work out from the key they share and what each said.
struct Secrets {
    master: [u8; 48],
    client: Half,
    server: Half,
}

impl Secrets {
    fn new(psk: &[u8], client_random: &[u8], server_random: &[u8]) -> Secrets {
        let n = (psk.len() as u16).to_be_bytes();
        let premaster = [&n[..], &vec![0; psk.len()], &n, psk].concat();
        let mut master = [0; 48];
        prf(&premaster, b"master secret", &[client_random, server_random].concat(), &mut master);
        let mut block = [0; 40];
        prf(&master, b"key expansion", &[server_random, client_random].concat(), &mut block);
        Secrets { master, client: Half::new(&block[..16], &block[32..36]), server: Half::new(&block[16..32], &block[36..]) }
    }

    /// What a Finished message must carry, after the messages in `said`.
    fn finished(&self, label: &[u8], said: &[u8]) -> [u8; 12] {
        let mut out = [0; 12];
        prf(&self.master, label, digest::digest(&digest::SHA256, said).as_ref(), &mut out);
        out
    }
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// The records in a datagram: kind, number, body.
fn records(mut datagram: &[u8]) -> Vec<(u8, u64, &[u8])> {
    let mut out = Vec::new();
    while datagram.len() >= 13 {
        let number = u64::from_be_bytes(datagram[3..11].try_into().unwrap());
        let end = 13 + u16::from_be_bytes([datagram[11], datagram[12]]) as usize;
        if end > datagram.len() {
            break;
        }
        out.push((datagram[0], number, &datagram[13..end]));
        datagram = &datagram[end..];
    }
    out
}

/// A handshake message: kind, sequence number, the whole of it, its body.
type Message<'a> = (u8, u16, &'a [u8], &'a [u8]);

/// The handshake messages in a record. None if one is in pieces or cut
/// short.
fn messages(mut body: &[u8]) -> Option<Vec<Message<'_>>> {
    let mut out = Vec::new();
    while !body.is_empty() {
        let three = |at: usize| body.get(at..at + 3).map(|b| u32::from_be_bytes([0, b[0], b[1], b[2]]) as usize);
        let (length, offset, piece) = (three(1)?, three(6)?, three(9)?);
        let whole = body.get(..12 + length)?;
        if offset != 0 || piece != length {
            return None;
        }
        out.push((body[0], u16::from_be_bytes([body[4], body[5]]), whole, &whole[12..]));
        body = &body[12 + length..];
    }
    Some(out)
}

/// `len` bytes at `at`, moving it on.
fn take<'a>(from: &'a [u8], at: &mut usize, len: usize) -> Option<&'a [u8]> {
    let part = from.get(*at..*at + len)?;
    *at += len;
    Some(part)
}

fn client_hello(random: &[u8], cookie: &[u8]) -> Vec<u8> {
    let mut b = VERSION.to_vec();
    b.extend(random);
    b.push(0);
    b.push(cookie.len() as u8);
    b.extend(cookie);
    b.extend([0, 2, SUITE[0], SUITE[1]]);
    // No compression, and no extensions.
    b.extend([1, 0]);
    b
}

/// A connection that has shown both ends hold the key.
pub struct Session {
    socket: UdpSocket,
    secrets: Secrets,
    sent: u64,
}

impl Session {
    /// Connect to `to` as `identity`, which the server knows `psk` for.
    pub fn connect(to: SocketAddr, identity: &[u8], psk: &[u8], stop: &AtomicBool) -> Result<Session, String> {
        let io = |e: std::io::Error| e.to_string();
        let socket = UdpSocket::bind(if to.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).map_err(io)?;
        socket.connect(to).map_err(io)?;
        socket.set_read_timeout(Some(Duration::from_millis(50))).map_err(io)?;
        let mut random = [0; 32];
        ring::rand::SystemRandom::new().fill(&mut random).map_err(|_| "no random numbers")?;

        // What is waiting for an answer: records' kinds, whether they are
        // sealed, and what they carry. Sent again, they get new numbers.
        let mut flight = vec![(HANDSHAKE, false, message(CLIENT_HELLO, 0, &client_hello(&random, &[])))];
        // Every handshake message since the hello that was taken up.
        let mut said = flight[0].2.clone();
        let (mut plain, mut sealed) = (0u64, SECURED);
        let (mut next_out, mut next_in) = (1u16, 0u16);
        let mut server_random: Option<Vec<u8>> = None;
        let mut secrets: Option<Secrets> = None;
        let send = |flight: &[(u8, bool, Vec<u8>)], secrets: &Option<Secrets>, plain: &mut u64, sealed: &mut u64| -> Result<(), String> {
            let mut datagram = Vec::new();
            for (kind, seal, body) in flight {
                match (seal, secrets) {
                    (true, Some(s)) => {
                        datagram.extend(s.client.seal(*kind, *sealed, body));
                        *sealed += 1;
                    }
                    _ => {
                        datagram.extend(record(*kind, *plain, body));
                        *plain += 1;
                    }
                }
            }
            socket.send(&datagram).map(|_| ()).map_err(|e| if e.kind() == std::io::ErrorKind::ConnectionRefused { "it is not taking a stream".to_string() } else { e.to_string() })
        };
        send(&flight, &secrets, &mut plain, &mut sealed)?;
        let end = Instant::now() + HANDSHAKE_TIME;
        let (mut resend, mut again) = (RESEND, Instant::now() + RESEND);
        let mut buffer = [0; 2048];
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err("stopped".into());
            }
            if Instant::now() >= end {
                return Err("no answer to the stream".into());
            }
            if Instant::now() >= again {
                send(&flight, &secrets, &mut plain, &mut sealed)?;
                resend *= 2;
                again = Instant::now() + resend;
            }
            let n = match socket.recv(&mut buffer) {
                Ok(n) => n,
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => return Err("it is not taking a stream".into()),
                Err(e) => return Err(e.to_string()),
            };
            for (kind, number, body) in records(&buffer[..n]) {
                let opened;
                let body = match (number >= SECURED, &secrets) {
                    (false, _) => body,
                    (true, Some(s)) => match s.server.open(kind, number, body) {
                        Some(b) => {
                            opened = b;
                            &opened[..]
                        }
                        None => continue,
                    },
                    (true, None) => continue,
                };
                if kind == ALERT {
                    return Err("it refused the stream: pair it again if it was reset".into());
                }
                if kind != HANDSHAKE {
                    continue;
                }
                for (what, seq, whole, body) in messages(body).ok_or("an answer in pieces")? {
                    // One seen before, sent again.
                    if seq != next_in {
                        continue;
                    }
                    next_in += 1;
                    let short = || "an answer cut short".to_string();
                    match (what, number >= SECURED) {
                        // It wants to hear from this address twice before it
                        // does any work.
                        (HELLO_VERIFY, false) if server_random.is_none() => {
                            let cookie = body.get(2).and_then(|n| body.get(3..3 + *n as usize)).ok_or_else(short)?;
                            flight = vec![(HANDSHAKE, false, message(CLIENT_HELLO, next_out, &client_hello(&random, cookie)))];
                            next_out += 1;
                            said = flight[0].2.clone();
                            send(&flight, &secrets, &mut plain, &mut sealed)?;
                            again = Instant::now() + resend;
                        }
                        (SERVER_HELLO, false) if server_random.is_none() => {
                            let mut at = 2;
                            server_random = Some(take(body, &mut at, 32).ok_or_else(short)?.to_vec());
                            let session = *take(body, &mut at, 1).ok_or_else(short)?.first().unwrap() as usize;
                            take(body, &mut at, session).ok_or_else(short)?;
                            if take(body, &mut at, 2).ok_or_else(short)? != SUITE {
                                return Err("it chose a cipher this console does not have".into());
                            }
                            said.extend(whole);
                        }
                        // A hint at which key, when there is only the one.
                        (SERVER_KEY_EXCHANGE, false) if server_random.is_some() && secrets.is_none() => said.extend(whole),
                        (SERVER_HELLO_DONE, false) if server_random.is_some() && secrets.is_none() => {
                            said.extend(whole);
                            let s = Secrets::new(psk, &random, server_random.as_ref().unwrap());
                            let who = [&(identity.len() as u16).to_be_bytes()[..], identity].concat();
                            let exchange = message(CLIENT_KEY_EXCHANGE, next_out, &who);
                            said.extend(&exchange);
                            let finished = message(FINISHED, next_out + 1, &s.finished(b"client finished", &said));
                            next_out += 2;
                            said.extend(&finished);
                            flight = vec![(HANDSHAKE, false, exchange), (CHANGE, false, vec![1]), (HANDSHAKE, true, finished)];
                            secrets = Some(s);
                            send(&flight, &secrets, &mut plain, &mut sealed)?;
                            again = Instant::now() + resend;
                        }
                        (FINISHED, true) => {
                            let s = secrets.take().expect("sealed records have been opened");
                            if !same(body, &s.finished(b"server finished", &said)) {
                                return Err("it does not hold this console's streaming key".into());
                            }
                            socket.set_nonblocking(true).map_err(io)?;
                            return Ok(Session { socket, secrets: s, sent: sealed });
                        }
                        _ => return Err("an answer out of turn".into()),
                    }
                }
            }
        }
    }

    pub fn send(&mut self, data: &[u8]) -> std::io::Result<()> {
        let sealed = self.secrets.client.seal(DATA, self.sent, data);
        self.sent += 1;
        self.socket.send(&sealed).map(|_| ())
    }

    /// Whether the other end has said it is done, or is no longer there.
    pub fn hung_up(&mut self) -> bool {
        let mut buffer = [0; 2048];
        loop {
            match self.socket.recv(&mut buffer) {
                Ok(n) => {
                    if records(&buffer[..n]).into_iter().any(|(kind, number, body)| kind == ALERT && self.secrets.server.open(kind, number, body).is_some()) {
                        return true;
                    }
                }
                Err(e) => return e.kind() == std::io::ErrorKind::ConnectionRefused,
            }
        }
    }
}

impl Drop for Session {
    /// Say so, so the other end need not wait to find out.
    fn drop(&mut self) {
        // A warning (1) that this end is closing (0).
        let _ = self.socket.send(&self.secrets.client.seal(ALERT, self.sent, &[1, 0]));
    }
}

/// A server for tests: the other half of the handshake, done the long way
/// round so that it does not simply agree with the client's own mistakes
/// about who says what when.
#[cfg(test)]
pub mod fake {
    use super::*;
    use std::sync::mpsc::Sender;

    /// What a server heard from a client that proved itself.
    #[derive(Debug, PartialEq)]
    pub enum Heard {
        Connected,
        Data(Vec<u8>),
        Closed,
    }

    /// Serve one client after another on `socket`, each expected to be
    /// `identity` holding `psk`. The first datagram of each is dropped, as
    /// networks do.
    pub fn serve(socket: UdpSocket, identity: &'static str, psk: Vec<u8>, heard: Sender<Heard>) {
        std::thread::spawn(move || {
            let mut buffer = [0; 2048];
            let server_random = [7; 32];
            let (mut out, mut sealed_out) = (0u64, SECURED);
            let (mut client_random, mut said, mut secrets, mut up, mut dropped) = (Vec::new(), Vec::new(), None::<Secrets>, false, false);
            loop {
                let Ok((n, from)) = socket.recv_from(&mut buffer) else { return };
                for (kind, number, body) in records(&buffer[..n]) {
                    if number < SECURED && kind == HANDSHAKE {
                        let all = messages(body).unwrap();
                        let (what, seq, whole, body) = all[0];
                        if what == CLIENT_HELLO {
                            let cookie = body[35] as usize;
                            if cookie == 0 {
                                // A new client.
                                (out, sealed_out, secrets, up) = (0, SECURED, None, false);
                                if !std::mem::replace(&mut dropped, true) {
                                    continue;
                                }
                                socket.send_to(&record(HANDSHAKE, out, &message(HELLO_VERIFY, 0, &[VERSION[0], VERSION[1], 3, b'y', b'e', b's'])), from).unwrap();
                                out += 1;
                                continue;
                            }
                            assert_eq!((&body[36..36 + cookie], seq), (&b"yes"[..], 1));
                            assert_eq!(&body[36 + cookie..], [0, 2, SUITE[0], SUITE[1], 1, 0]);
                            client_random = body[2..34].to_vec();
                            said = whole.to_vec();
                            let hello = message(SERVER_HELLO, 1, &[&VERSION[..], &server_random, &[0], &SUITE, &[0]].concat());
                            let done = message(SERVER_HELLO_DONE, 2, &[]);
                            said.extend(&hello);
                            said.extend(&done);
                            // Both in the one record, as servers may.
                            socket.send_to(&record(HANDSHAKE, out, &[hello, done].concat()), from).unwrap();
                            out += 1;
                        } else if what == CLIENT_KEY_EXCHANGE && secrets.is_none() {
                            if &body[2..] != identity.as_bytes() {
                                // Nobody it knows (2: fatal; 115: unknown identity).
                                socket.send_to(&record(ALERT, out, &[2, 115]), from).unwrap();
                                continue;
                            }
                            said.extend(whole);
                            secrets = Some(Secrets::new(&psk, &client_random, &server_random));
                        }
                    } else if number >= SECURED
                        && let Some(s) = &secrets
                    {
                        let Some(plain) = s.client.open(kind, number, body) else {
                            // Not sealed with the key: a bad record (20).
                            socket.send_to(&record(ALERT, out, &[2, 20]), from).unwrap();
                            secrets = None;
                            continue;
                        };
                        match kind {
                            HANDSHAKE if !up => {
                                let (what, _, whole, body) = messages(&plain).unwrap()[0];
                                assert_eq!(what, FINISHED);
                                assert_eq!(body, s.finished(b"client finished", &said));
                                said.extend(whole);
                                let finished = message(FINISHED, 3, &s.finished(b"server finished", &said));
                                socket.send_to(&[record(CHANGE, out, &[1]), s.server.seal(HANDSHAKE, sealed_out, &finished)].concat(), from).unwrap();
                                (out, sealed_out, up) = (out + 1, sealed_out + 1, true);
                                let _ = heard.send(Heard::Connected);
                            }
                            DATA if up => {
                                let _ = heard.send(Heard::Data(plain));
                            }
                            ALERT if up => {
                                assert_eq!(plain, [1, 0]);
                                let _ = heard.send(Heard::Closed);
                                secrets = None;
                            }
                            _ => {}
                        }
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{Heard, serve};
    use super::*;

    fn server(psk: &[u8]) -> (SocketAddr, std::sync::mpsc::Receiver<Heard>) {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let (to, (tx, rx)) = (socket.local_addr().unwrap(), std::sync::mpsc::channel());
        serve(socket, "console", psk.to_vec(), tx);
        (to, rx)
    }

    #[test]
    fn what_is_sent_reaches_a_server_that_shares_the_key() {
        let (to, heard) = server(b"0123456789abcdef");
        // The first hello is lost, and sent again.
        let mut session = Session::connect(to, b"console", b"0123456789abcdef", &AtomicBool::new(false)).unwrap_or_else(|e| panic!("{e}"));
        let next = || heard.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(next(), Heard::Connected);
        session.send(b"one").unwrap();
        session.send(b"two").unwrap();
        assert_eq!((next(), next()), (Heard::Data(b"one".to_vec()), Heard::Data(b"two".to_vec())));
        assert!(!session.hung_up());
        drop(session);
        assert_eq!(next(), Heard::Closed);
    }

    #[test]
    fn a_server_with_another_key_or_no_server_is_not_sent_to() {
        let (to, heard) = server(b"0123456789abcdef");
        let stop = AtomicBool::new(false);
        assert!(Session::connect(to, b"console", b"another key 0123", &stop).is_err_and(|e| e.contains("refused")));
        assert!(Session::connect(to, b"stranger", b"0123456789abcdef", &stop).is_err_and(|e| e.contains("refused")));
        assert!(heard.try_recv().is_err());
        let nobody = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert!(Session::connect(nobody, b"console", b"0123456789abcdef", &stop).is_err());
    }

    /// Against OpenSSL's server, which this console shares no code with:
    /// `cargo test -- --ignored openssl`, with `openssl` installed.
    #[test]
    #[ignore = "needs the openssl command"]
    fn openssl_takes_the_handshake_and_reads_what_is_sent() {
        use std::io::Read;
        let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut server = std::process::Command::new("openssl")
            .args(["s_server", "-dtls1_2", "-nocert", "-psk_identity", "console", "-psk", "30313233343536373839616263646566", "-cipher", "PSK-AES128-GCM-SHA256", "-accept"])
            .arg(format!("127.0.0.1:{port}"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let to = SocketAddr::from(([127, 0, 0, 1], port));
        let connected = Session::connect(to, b"console", b"0123456789abcdef", &AtomicBool::new(false)).and_then(|mut s| s.send(b"hello from the console\n").map_err(|e| e.to_string()));
        std::thread::sleep(Duration::from_millis(500));
        server.kill().unwrap();
        server.wait().unwrap();
        let mut said = String::new();
        server.stdout.take().unwrap().read_to_string(&mut said).unwrap();
        connected.unwrap_or_else(|e| panic!("{e}: {said}"));
        assert!(said.contains("hello from the console"), "{said}");
    }
}
