//! Philips Hue lights, through their bridge on the local network (its
//! CLIP API, version 2, over HTTPS).
//!
//! A bridge passes on about ten light commands a second, far fewer than a
//! fade has steps. So each bridge has a thread of its own that sends the
//! light waiting longest its latest state, and asks it to take as long
//! getting there as it will be until its next turn: a fade stays smooth,
//! and the more lights move at once the coarser its steps.
//!
//! A bridge can instead be streamed to (its Entertainment API): the lights
//! of one entertainment area, made in the Hue app, are all sent their
//! states 50 times a second over an encrypted connection of its own
//! (`dtls`), as fast as DMX. Which it is, is each bridge's setting. Lights
//! outside the area, and all of them while a stream cannot be had, go the
//! ordinary way.
//!
//! Bridges sign their own certificates, so there is no authority to check
//! one against. The certificate seen when pairing is kept with the key, and
//! only a bridge that proves it holds that certificate is sent the key.

mod dtls;
mod stream;

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use airsplice_fixture::hue::{Color, FULL, State};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, ring as provider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Between commands to one bridge: ten a second is what it passes on.
const COMMAND: Duration = Duration::from_millis(100);
/// How long a bridge that is not answering, or a light that is not, waits
/// to be tried again.
const RETRY: Duration = Duration::from_secs(5);
/// How long a bridge that says it is too busy is left alone.
const BUSY: Duration = Duration::from_secs(1);
/// How often a bridge being streamed to is asked whether it still is: it
/// does not say when another app takes the area.
const CHECK: Duration = Duration::from_secs(3);
/// Where bridges take streams.
const STREAM_PORT: u16 = 2100;
const TIMEOUT: Duration = Duration::from_secs(4);
/// How long pairing waits for the bridge's button.
pub const PAIR_TIME: Duration = Duration::from_secs(30);
/// The most of an answer read: a full bridge's lights are well under it.
const MAX_BODY: u64 = 8 << 20;

/// A bridge this console is paired with. Not `Debug`: the key is a secret.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Bridge {
    pub id: String,
    pub name: String,
    /// Its IP address, optionally with a port.
    pub host: String,
    /// The key it gave this console.
    pub key: String,
    /// Its certificate's SHA-256, in hex.
    pub certificate: String,
    /// The key it gave for streaming: 16 bytes, in hex.
    #[serde(default)]
    pub client_key: String,
    /// The entertainment area streamed to; none to send its lights one at
    /// a time.
    #[serde(default)]
    pub area: Option<String>,
}

/// An entertainment area on a bridge: lights that can be streamed to
/// together.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub id: String,
    pub name: String,
    /// Its channels, and the light each is (or is a part of).
    pub channels: Vec<(u8, String)>,
}

/// What a light can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Color,
    /// Whites from warm to cool.
    Ambiance,
    /// One white, dimmed.
    White,
}

/// A light on a bridge.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// The whites it makes, coolest and warmest, in mirek.
    pub mirek: (u16, u16),
}

/// A typed bridge address: an IP address, optionally with a port.
pub fn parse_host(text: &str) -> Result<SocketAddr, String> {
    let t = text.trim();
    t.parse::<IpAddr>().map(|ip| SocketAddr::new(ip, 443)).or_else(|_| t.parse()).map_err(|_| "the bridge's IP address, such as 192.168.1.20".into())
}

// ---- HTTPS ------------------------------------------------------------------

/// Accepts the one certificate pinned, or with none pinned, any, noting
/// which. Either way the bridge must prove the certificate is its own.
#[derive(Debug)]
struct Pin {
    want: Option<String>,
    seen: Mutex<Option<String>>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let print: String = ring::digest::digest(&ring::digest::SHA256, cert).as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let same = self.want.as_ref().is_none_or(|w| *w == print);
        *self.seen.lock().unwrap() = Some(print);
        if same { Ok(ServerCertVerified::assertion()) } else { Err(rustls::CertificateError::ApplicationVerificationFailure.into()) }
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

type Connection = BufReader<StreamOwned<ClientConnection, TcpStream>>;

/// One connection to a bridge, kept open between requests.
struct Client {
    to: SocketAddr,
    pin: Arc<Pin>,
    config: Arc<ClientConfig>,
    open: Option<Connection>,
    /// Who the bridge last said this console's key makes it.
    application: Option<String>,
}

impl Client {
    fn new(to: SocketAddr, certificate: Option<String>) -> Result<Self, String> {
        let provider = Arc::new(provider::default_provider());
        let pin = Arc::new(Pin { want: certificate, seen: Mutex::default(), provider: provider.clone() });
        let config = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(|e| e.to_string())?;
        let config = config.dangerous().with_custom_certificate_verifier(pin.clone()).with_no_client_auth();
        Ok(Client { to, pin, config: Arc::new(config), open: None, application: None })
    }

    /// The certificate the bridge last showed.
    fn seen(&self) -> Option<String> {
        self.pin.seen.lock().unwrap().clone()
    }

    fn connect(&self) -> std::io::Result<Connection> {
        let tcp = TcpStream::connect_timeout(&self.to, TIMEOUT)?;
        tcp.set_read_timeout(Some(TIMEOUT))?;
        tcp.set_write_timeout(Some(TIMEOUT))?;
        tcp.set_nodelay(true)?;
        let tls = ClientConnection::new(self.config.clone(), ServerName::IpAddress(self.to.ip().into())).map_err(std::io::Error::other)?;
        Ok(BufReader::new(StreamOwned::new(tls, tcp)))
    }

    /// Send a request; the answer's status and JSON (null when it has none).
    fn request(&mut self, method: &str, path: &str, key: Option<&str>, body: Option<&Value>) -> Result<(u16, Value), String> {
        let body = body.map(Value::to_string).unwrap_or_default();
        let mut text = format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nContent-Length: {}\r\n", self.to.ip(), body.len());
        if let Some(key) = key {
            text += &format!("hue-application-key: {key}\r\n");
        }
        if !body.is_empty() {
            text += "Content-Type: application/json\r\n";
        }
        text += "\r\n";
        text += &body;
        // A connection kept open may have been closed by the bridge since:
        // then, and only then, it is worth a second try on a new one.
        if let Some(mut open) = self.open.take()
            && let Ok((status, body, keep, application)) = exchange(&mut open, &text)
        {
            self.open = keep.then_some(open);
            self.application = application.or(self.application.take());
            return Ok((status, parse(&body)));
        }
        let answer = self.connect().and_then(|mut open| exchange(&mut open, &text).map(|a| (open, a)));
        match answer {
            Ok((open, (status, body, keep, application))) => {
                self.open = keep.then_some(open);
                self.application = application.or(self.application.take());
                Ok((status, parse(&body)))
            }
            Err(_) if self.pin.want.is_some() && self.seen().is_some_and(|s| Some(s) != self.pin.want) => Err("its certificate is not the one it was paired with: pair it again if you reset or replaced it".into()),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => Err("no answer".into()),
            Err(e) => Err(e.to_string()),
        }
    }
}

fn parse(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap_or(Value::Null)
}

/// Send `request` and read the answer: its status, its body, whether the
/// connection can be used again, and who the bridge says is asking.
fn exchange<S: Read + Write>(open: &mut BufReader<S>, request: &str) -> std::io::Result<(u16, Vec<u8>, bool, Option<String>)> {
    let bad = |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, what.to_string());
    open.get_mut().write_all(request.as_bytes())?;
    open.get_mut().flush()?;
    // Lines of a length no bridge comes near, so a wrong device cannot fill
    // memory.
    let line = |open: &mut BufReader<S>| -> std::io::Result<String> {
        let mut l = String::new();
        open.by_ref().take(16 << 10).read_line(&mut l)?;
        if l.ends_with('\n') { Ok(l.trim_end().to_string()) } else { Err(std::io::ErrorKind::UnexpectedEof.into()) }
    };
    let first = line(open)?;
    let status: u16 = first.strip_prefix("HTTP/1.").and_then(|l| l.split(' ').nth(1)).and_then(|s| s.parse().ok()).ok_or_else(|| bad("not a Hue bridge"))?;
    let (mut length, mut chunked, mut keep, mut application) = (None, false, first.starts_with("HTTP/1.1"), None);
    for n in 0.. {
        let l = line(open)?;
        if l.is_empty() {
            break;
        }
        if n > 100 {
            return Err(bad("not a Hue bridge"));
        }
        let Some((name, value)) = l.split_once(':') else { continue };
        let (value, exact) = (value.trim().to_ascii_lowercase(), value.trim());
        match name.to_ascii_lowercase().as_str() {
            "hue-application-id" => application = Some(exact.to_string()),
            "content-length" => length = Some(value.parse::<u64>().map_err(|_| bad("a length that is not a number"))?),
            "transfer-encoding" => chunked = value.contains("chunked"),
            "connection" => keep = value != "close",
            _ => {}
        }
    }
    let mut body = Vec::new();
    let mut read = |open: &mut BufReader<S>, n: u64| -> std::io::Result<()> {
        if body.len() as u64 + n > MAX_BODY {
            return Err(bad("an answer too long"));
        }
        if open.by_ref().take(n).read_to_end(&mut body)? as u64 == n { Ok(()) } else { Err(std::io::ErrorKind::UnexpectedEof.into()) }
    };
    if chunked {
        loop {
            let size = line(open)?;
            let n = u64::from_str_radix(size.split(';').next().unwrap_or("").trim(), 16).map_err(|_| bad("a chunk with no size"))?;
            if n == 0 {
                while !line(open)?.is_empty() {}
                break;
            }
            read(open, n)?;
            line(open)?;
        }
    } else if let Some(n) = length {
        read(open, n)?;
    } else if status != 204 {
        // Until it closes.
        keep = false;
        match open.by_ref().take(MAX_BODY).read_to_end(&mut body) {
            Err(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => return Err(e),
            _ => {}
        }
    }
    Ok((status, body, keep, application))
}

// ---- what is asked ----------------------------------------------------------

/// What the bridge says went wrong, if it does.
fn complaint(status: u16, answer: &Value) -> Option<String> {
    if matches!(status, 401 | 403) {
        return Some("it no longer knows this console: pair it again".into());
    }
    let said = answer["errors"].as_array().and_then(|e| e.first()).map(|e| e["description"].as_str().unwrap_or("refused").to_string());
    said.or_else(|| (!(200..300).contains(&status)).then(|| format!("error {status}")))
}

/// The bridge's lights that can be dimmed (not its smart plugs), by name.
fn lights(answer: &Value) -> Vec<Light> {
    let mut out: Vec<Light> = answer["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|l| l["dimming"].is_object())
        .filter_map(|l| {
            let temperature = &l["color_temperature"];
            let mirek = |k: &str, or: u16| temperature["mirek_schema"][k].as_u64().and_then(|n| u16::try_from(n).ok()).unwrap_or(or);
            let (cool, warm) = (mirek("mirek_minimum", airsplice_fixture::hue::COOLEST), mirek("mirek_maximum", airsplice_fixture::hue::WARMEST));
            Some(Light {
                id: l["id"].as_str()?.into(),
                name: l["metadata"]["name"].as_str().unwrap_or("Hue light").into(),
                kind: if l["color"].is_object() {
                    Kind::Color
                } else if temperature.is_object() {
                    Kind::Ambiance
                } else {
                    Kind::White
                },
                mirek: (cool.min(warm), warm.max(cool)),
            })
        })
        .collect();
    out.sort_by_key(|l| l.name.to_lowercase());
    out
}

/// The request that puts `light` in `state`, taking `over` to get there.
fn command(light: &Light, state: State, over: Duration) -> Value {
    let mut c = serde_json::json!({ "on": { "on": state.brightness > 0 }, "dynamics": { "duration": over.as_millis() as u64 } });
    if state.brightness > 0 {
        c["dimming"] = serde_json::json!({ "brightness": (state.brightness as f64 / FULL as f64 * 1e4).round() / 100.0 });
        match state.color {
            Some(Color::Xy(x, y)) => c["color"] = serde_json::json!({ "xy": { "x": x as f64 / 1e4, "y": y as f64 / 1e4 } }),
            Some(Color::Mirek(m)) => c["color_temperature"] = serde_json::json!({ "mirek": m.clamp(light.mirek.0, light.mirek.1) }),
            None => {}
        }
    }
    c
}

// ---- a paired bridge --------------------------------------------------------

/// The bridge's entertainment areas, from what it says of them, of the
/// services that stream and of its lights.
fn areas(configurations: &Value, services: &Value, lights: &Value) -> Vec<Area> {
    let all = |v: &Value| v["data"].as_array().cloned().unwrap_or_default();
    let text = |v: &Value| v.as_str().map(String::from);
    // The light each device is, for services that do not name theirs.
    let owned: HashMap<String, String> = all(lights).iter().filter_map(|l| Some((text(&l["owner"]["rid"])?, text(&l["id"])?))).collect();
    let light: HashMap<String, String> = all(services)
        .iter()
        .filter_map(|s| {
            let named = text(&s["renderer_reference"]["rid"]).filter(|_| s["renderer_reference"]["rtype"] == "light");
            Some((text(&s["id"])?, named.or_else(|| owned.get(s["owner"]["rid"].as_str()?).cloned())?))
        })
        .collect();
    let mut out: Vec<Area> = all(configurations)
        .iter()
        .filter_map(|c| {
            let channels = c["channels"].as_array()?.iter().filter_map(|ch| {
                let members = ch["members"].as_array()?;
                Some((u8::try_from(ch["channel_id"].as_u64()?).ok()?, members.iter().find_map(|m| light.get(m["service"]["rid"].as_str()?))?.clone()))
            });
            let name = c["metadata"]["name"].as_str().or(c["name"].as_str()).unwrap_or("Entertainment area");
            // A stream names its area in exactly this many letters.
            Some(Area { id: text(&c["id"]).filter(|id| id.len() == stream::ID)?, name: name.into(), channels: channels.collect() })
        })
        .collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

#[derive(Default)]
struct Shared {
    /// What each light should show, by its id.
    want: BTreeMap<String, State>,
    lights: Vec<Light>,
    areas: Vec<Area>,
    /// The area to stream to.
    area: Option<String>,
    /// Whether a stream is up.
    streaming: bool,
    /// Why the bridge, or else a light on it, is not being reached.
    problem: Option<String>,
    /// Look for its lights and areas again.
    look: bool,
}

/// A paired bridge, its thread sending lights what they were last given.
pub struct Link {
    bridge: Bridge,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
}

impl Link {
    /// `changed` is set when its lights, areas or problem change.
    pub fn start(bridge: Bridge, changed: Arc<AtomicBool>) -> Self {
        Self::start_streaming_to(bridge, changed, STREAM_PORT)
    }

    fn start_streaming_to(bridge: Bridge, changed: Arc<AtomicBool>, port: u16) -> Self {
        let shared = Arc::new(Mutex::new(Shared { look: true, area: bridge.area.clone(), ..Shared::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        let (b, s, st) = (bridge.clone(), shared.clone(), stop.clone());
        if let Err(e) = std::thread::Builder::new().name("hue".into()).spawn(move || run(&b, port, &s, &st, &changed)) {
            shared.lock().unwrap().problem = Some(e.to_string());
        }
        Link { bridge, shared, stop }
    }

    /// The bridge as it was when this started: its area may have been set
    /// since.
    pub fn bridge(&self) -> &Bridge {
        &self.bridge
    }

    pub fn set(&self, want: BTreeMap<String, State>) {
        self.shared.lock().unwrap().want = want;
    }

    /// Stream to this entertainment area, or to none.
    pub fn set_area(&self, area: Option<String>) {
        self.shared.lock().unwrap().area = area;
    }

    pub fn look(&self) {
        self.shared.lock().unwrap().look = true;
    }

    pub fn lights(&self) -> Vec<Light> {
        self.shared.lock().unwrap().lights.clone()
    }

    pub fn areas(&self) -> Vec<Area> {
        self.shared.lock().unwrap().areas.clone()
    }

    pub fn is_streaming(&self) -> bool {
        self.shared.lock().unwrap().streaming
    }

    pub fn problem(&self) -> Option<String> {
        self.shared.lock().unwrap().problem.clone()
    }
}

impl Drop for Link {
    /// Its thread ends by itself: it may be waiting for the bridge, which
    /// whoever drops this should not.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Sleep up to `d`, waking early to stop.
fn wait(stop: &AtomicBool, d: Duration) {
    let end = Instant::now() + d;
    while !stop.load(Ordering::Relaxed) {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(Duration::from_millis(20)));
    }
}

fn run(bridge: &Bridge, port: u16, shared: &Arc<Mutex<Shared>>, stop: &AtomicBool, changed: &AtomicBool) {
    let say = |problem: Option<String>, streaming: bool| {
        let mut s = shared.lock().unwrap();
        if s.problem != problem || s.streaming != streaming {
            (s.problem, s.streaming) = (problem, streaming);
            changed.store(true, Ordering::Relaxed);
        }
    };
    let client = parse_host(&bridge.host).and_then(|to| Ok((to, Client::new(to, Some(bridge.certificate.clone()))?)));
    let (to, client) = match client {
        Ok(c) => c,
        Err(e) => return say(Some(e), false),
    };
    let mut sender = Sender {
        bridge,
        stream_to: SocketAddr::new(to.ip(), port),
        client,
        known: Vec::new(),
        areas: Vec::new(),
        sent: HashMap::new(),
        turn: HashMap::new(),
        failed: BTreeMap::new(),
        stream: None,
        no_stream: None,
        stream_at: Instant::now(),
    };
    while !stop.load(Ordering::Relaxed) {
        match sender.step(shared, changed) {
            Ok(pause) => {
                say(sender.no_stream.clone().or_else(|| sender.failed.values().next().map(|(_, e)| e.clone())), sender.stream.as_ref().is_some_and(stream::Stream::is_up));
                wait(stop, pause);
            }
            Err(e) => {
                // Once it is back, every light is told afresh, and the
                // stream begun again.
                sender.sent.clear();
                sender.stream = None;
                shared.lock().unwrap().look = true;
                say(Some(e), false);
                wait(stop, RETRY);
            }
        }
    }
    sender.end_stream(None, true);
}

/// What a bridge's thread keeps between one thing sent and the next.
struct Sender<'a> {
    bridge: &'a Bridge,
    stream_to: SocketAddr,
    client: Client,
    known: Vec<Light>,
    areas: Vec<Area>,
    /// What each light was last sent, one at a time.
    sent: HashMap<String, State>,
    /// When each light last had its turn, and those that failed on it.
    turn: HashMap<String, Instant>,
    failed: BTreeMap<String, (Instant, String)>,
    /// The stream, or why there is none, and when next to ask after it or
    /// to try for one.
    stream: Option<stream::Stream>,
    no_stream: Option<String>,
    stream_at: Instant,
}

impl Sender<'_> {
    /// Ask for something; the answer, or what the bridge said against it.
    fn ask(&mut self, method: &str, path: &str, body: Option<&Value>) -> Result<Result<Value, String>, String> {
        let (status, answer) = self.client.request(method, path, Some(&self.bridge.key), body)?;
        Ok(complaint(status, &answer).map_or(Ok(answer), Err))
    }

    /// Stop streaming. `tell` the bridge only when it is this console's
    /// stream to stop: another app may have the area by now.
    fn end_stream(&mut self, why: Option<String>, tell: bool) {
        let Some(stream) = self.stream.take() else { return };
        let (area, lights) = (stream.area.clone(), stream.lights.clone());
        drop(stream);
        if tell {
            let _ = self.ask("PUT", &format!("/clip/v2/resource/entertainment_configuration/{area}"), Some(&serde_json::json!({ "action": "stop" })));
        }
        // Its lights are sent one at a time from here.
        self.sent.retain(|id, _| !lights.contains(id));
        self.stream_at = Instant::now() + if why.is_some() { RETRY } else { Duration::ZERO };
        self.no_stream = why;
    }

    /// Have the bridge take a stream for the area, and start one. The
    /// outer error is the bridge not being reached.
    fn begin_stream(&mut self, id: &str, shared: &Arc<Mutex<Shared>>) -> Result<Result<stream::Stream, String>, String> {
        let Some(area) = self.areas.iter().find(|a| a.id == id).cloned() else {
            return Ok(Err("its entertainment area is not there any more: choose how to connect in Settings".into()));
        };
        let Some(key) = stream::key(&self.bridge.client_key) else {
            return Ok(Err("it gave no key for streaming: forget it and pair it again".into()));
        };
        // Who it takes this console for is who the stream must come from.
        if let Err(e) = self.ask("GET", "/auth/v1", None)? {
            return Ok(Err(e));
        }
        let Some(who) = self.client.application.clone() else {
            return Ok(Err("it does not take streams".into()));
        };
        if let Err(e) = self.ask("PUT", &format!("/clip/v2/resource/entertainment_configuration/{id}"), Some(&serde_json::json!({ "action": "start" })))? {
            return Ok(Err(format!("{}: {e}", area.name)));
        }
        Ok(Ok(stream::Stream::start(self.stream_to, who, key, area, shared.clone())))
    }

    /// Do the next thing; how long to leave the bridge alone after it. An
    /// error is the bridge not being reached.
    fn step(&mut self, shared: &Arc<Mutex<Shared>>, changed: &AtomicBool) -> Result<Duration, String> {
        let (mut want, look, area) = {
            let mut s = shared.lock().unwrap();
            (s.want.clone(), std::mem::take(&mut s.look), s.area.clone())
        };
        if look {
            let lit = self.ask("GET", "/clip/v2/resource/light", None)??;
            // A bridge that has no areas may not know the question.
            let configurations = self.ask("GET", "/clip/v2/resource/entertainment_configuration", None)?.unwrap_or_default();
            let services = self.ask("GET", "/clip/v2/resource/entertainment", None)?.unwrap_or_default();
            self.known = lights(&lit);
            self.areas = areas(&configurations, &services, &lit);
            self.failed.clear();
            let mut s = shared.lock().unwrap();
            (s.lights, s.areas) = (self.known.clone(), self.areas.clone());
            changed.store(true, Ordering::Relaxed);
        }

        if self.stream.as_ref().is_some_and(|s| Some(&s.area) != area.as_ref()) {
            self.end_stream(None, true);
        }
        if let Some(e) = self.stream.as_ref().and_then(stream::Stream::failed) {
            self.end_stream(Some(e), false);
        }
        if let Some(s) = self.stream.as_ref().filter(|_| Instant::now() >= self.stream_at) {
            let now = self.ask("GET", &format!("/clip/v2/resource/entertainment_configuration/{}", s.area), None)?.unwrap_or_default();
            let (now, mine) = (&now["data"][0], self.client.application.as_deref());
            if now["status"] != "active" || now["active_streamer"]["rid"].as_str().is_some_and(|by| Some(by) != mine) {
                self.end_stream(Some("its entertainment area was stopped, or taken by another app".into()), false);
            } else {
                self.stream_at = Instant::now() + CHECK;
            }
        }
        match &area {
            None => self.no_stream = None,
            Some(id) if self.stream.is_none() && Instant::now() >= self.stream_at => match self.begin_stream(id, shared)? {
                Ok(s) => {
                    self.sent.retain(|id, _| !s.lights.contains(id));
                    (self.stream, self.no_stream, self.stream_at) = (Some(s), None, Instant::now() + CHECK);
                }
                Err(e) => {
                    // The area may have been made since last looking.
                    shared.lock().unwrap().look = true;
                    (self.no_stream, self.stream_at) = (Some(e), Instant::now() + RETRY);
                }
            },
            Some(_) => {}
        }

        // The rest, one at a time.
        if let Some(s) = &self.stream {
            want.retain(|id, _| !s.lights.contains(id));
        }
        self.sent.retain(|id, _| want.contains_key(id));
        self.failed.retain(|id, _| want.contains_key(id));
        let waiting: Vec<&String> = want.iter().filter(|(id, s)| self.sent.get(*id) != Some(s) && self.failed.get(*id).is_none_or(|(at, _)| at.elapsed() >= RETRY)).map(|(id, _)| id).collect();
        // The longest without a turn; one that never had one, first.
        let Some(id) = waiting.iter().min_by_key(|id| self.turn.get(**id)).map(|id| id.to_string()) else {
            return Ok(Duration::from_millis(20));
        };
        let started = Instant::now();
        self.turn.insert(id.clone(), started);
        let state = want[&id];
        let result = match self.known.iter().find(|l| l.id == id) {
            None => Err("a patched light is not on this bridge".to_string()),
            Some(light) => {
                let body = command(light, state, COMMAND * waiting.len() as u32);
                match self.client.request("PUT", &format!("/clip/v2/resource/light/{id}"), Some(&self.bridge.key), Some(&body))? {
                    (429, _) => return Ok(BUSY),
                    (status, a) => complaint(status, &a).map_or(Ok(()), |c| Err(if matches!(status, 401 | 403) { c } else { format!("{}: {c}", light.name) })),
                }
            }
        };
        match result {
            Ok(()) => {
                self.sent.insert(id.clone(), state);
                self.failed.remove(&id);
            }
            Err(e) => {
                self.failed.insert(id, (Instant::now(), e));
            }
        }
        Ok(COMMAND.saturating_sub(started.elapsed()))
    }
}

// ---- pairing ----------------------------------------------------------------

/// How pairing is going.
#[derive(Clone, PartialEq)]
pub enum Progress {
    Connecting,
    /// Waiting for the button on the bridge to be pressed.
    Button,
    Done(Bridge),
    Failed(String),
}

/// Pairing with a bridge, on a thread of its own.
pub struct Pairing {
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
}

impl Pairing {
    pub fn start(host: &str) -> Result<Self, String> {
        let to = parse_host(host)?;
        let (progress, stop) = (Arc::new(Mutex::new(Progress::Connecting)), Arc::new(AtomicBool::new(false)));
        let (p, st, host) = (progress.clone(), stop.clone(), host.trim().to_string());
        std::thread::Builder::new()
            .name("hue pairing".into())
            .spawn(move || {
                let end = match pair(to, &host, &st, || *p.lock().unwrap() = Progress::Button) {
                    Ok(b) => Progress::Done(b),
                    Err(e) => Progress::Failed(e),
                };
                *p.lock().unwrap() = end;
            })
            .map_err(|e| e.to_string())?;
        Ok(Pairing { progress, stop })
    }

    /// Pairing that has already finished with `bridge`: a stand-in's
    /// (`devices::StandIns`).
    pub fn done(bridge: Bridge) -> Self {
        Pairing { progress: Arc::new(Mutex::new(Progress::Done(bridge))), stop: Arc::new(AtomicBool::new(false)) }
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().unwrap().clone()
    }
}

impl Drop for Pairing {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn pair(to: SocketAddr, host: &str, stop: &AtomicBool, button: impl FnOnce()) -> Result<Bridge, String> {
    let mut client = Client::new(to, None)?;
    let (_, about) = client.request("GET", "/api/0/config", None, None)?;
    let id = about["bridgeid"].as_str().ok_or("that is not a Hue bridge")?.to_ascii_lowercase();
    let name = about["name"].as_str().unwrap_or("Hue bridge").to_string();
    // From here on, only the bridge that answered.
    let certificate = client.seen().ok_or("it showed no certificate")?;
    let mut client = Client::new(to, Some(certificate.clone()))?;
    button();
    let ask = serde_json::json!({ "devicetype": "airsplice_lighting#console", "generateclientkey": true });
    let end = Instant::now() + PAIR_TIME;
    while !stop.load(Ordering::Relaxed) {
        let (status, answer) = client.request("POST", "/api", None, Some(&ask))?;
        if let Some(key) = answer[0]["success"]["username"].as_str() {
            // It goes into a header.
            if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
                return Err("it gave a key that cannot be used".into());
            }
            // One that gives no key for streaming is not streamed to.
            let client_key = answer[0]["success"]["clientkey"].as_str().filter(|k| stream::key(k).is_some()).unwrap_or_default();
            return Ok(Bridge { id, name, host: host.into(), key: key.into(), certificate, client_key: client_key.into(), area: None });
        }
        // 101: the button has not been pressed.
        let error = &answer[0]["error"];
        if status != 429 && error["type"] != 101 {
            return Err(error["description"].as_str().map_or_else(|| format!("error {status}"), String::from));
        }
        if Instant::now() >= end {
            return Err("the button was not pressed in time".into());
        }
        wait(stop, Duration::from_secs(1));
    }
    Err("stopped".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use airsplice_fixture::hue::Hue;
    use std::net::TcpListener;

    /// A request: its line, key and body, and when it came.
    type Asked = (String, String, Value, Instant);

    /// The fake's entertainment area, and the key it gives for streaming.
    const AREA: &str = "5a1e5a1e-0000-4000-8000-00000000a4ea";
    const CLIENT_KEY: &str = "000102030405060708090a0b0c0d0e0f";

    /// A bridge on this computer, with one color light, one white one, a
    /// light that is switched off at the wall and a smart plug, and an
    /// entertainment area with the color light in it.
    struct Fake {
        host: String,
        asked: Arc<Mutex<Vec<Asked>>>,
        pressed: Arc<AtomicBool>,
        busy: Arc<AtomicBool>,
        /// Another app has its entertainment area.
        taken: Arc<AtomicBool>,
        /// Where it takes a stream, and what it has heard on it.
        stream_port: u16,
        streamed: Mutex<std::sync::mpsc::Receiver<dtls::fake::Heard>>,
    }

    impl Fake {
        fn start() -> Fake {
            let made = rcgen::generate_simple_self_signed(["001788fffe000001".to_string()]).unwrap();
            let key = rustls::pki_types::PrivateKeyDer::try_from(made.signing_key.serialize_der()).unwrap();
            let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider::default_provider()))
                .with_protocol_versions(&[&rustls::version::TLS12])
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![made.cert.der().clone()], key)
                .unwrap();
            let config = Arc::new(config);
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
            let (hears, streamed) = std::sync::mpsc::channel();
            let fake = Fake {
                host: listener.local_addr().unwrap().to_string(),
                asked: Arc::default(),
                pressed: Arc::default(),
                busy: Arc::default(),
                taken: Arc::default(),
                stream_port: udp.local_addr().unwrap().port(),
                streamed: Mutex::new(streamed),
            };
            dtls::fake::serve(udp, "app-1", stream::key(CLIENT_KEY).unwrap(), hears);
            let (asked, pressed, busy, taken) = (fake.asked.clone(), fake.pressed.clone(), fake.busy.clone(), fake.taken.clone());
            std::thread::spawn(move || {
                for tcp in listener.incoming().flatten() {
                    let (config, asked, pressed, busy, taken) = (config.clone(), asked.clone(), pressed.clone(), busy.clone(), taken.clone());
                    std::thread::spawn(move || {
                        let tls = rustls::ServerConnection::new(config).unwrap();
                        let mut open = BufReader::new(StreamOwned::new(tls, tcp));
                        while let Some((line, key, body)) = heard(&mut open) {
                            let (status, answer) = answer(&line, &key, &pressed, &busy, &taken);
                            asked.lock().unwrap().push((line, key, body, Instant::now()));
                            // In chunks, as bridges send.
                            let (a, b) = answer.split_at(answer.len() / 2);
                            let text = format!("HTTP/1.1 {status} X\r\nhue-application-id: app-1\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n", a.len(), b.len());
                            if open.get_mut().write_all(text.as_bytes()).and_then(|()| open.get_mut().flush()).is_err() {
                                break;
                            }
                        }
                    });
                }
            });
            fake
        }

        fn puts(&self, light: &str) -> Vec<(Value, Instant)> {
            self.asked.lock().unwrap().iter().filter(|(l, ..)| *l == format!("PUT /clip/v2/resource/light/{light}")).map(|(_, _, b, at)| (b.clone(), *at)).collect()
        }

        /// What its entertainment area has been told to do.
        fn actions(&self) -> Vec<String> {
            self.asked.lock().unwrap().iter().filter(|(l, ..)| *l == format!("PUT /clip/v2/resource/entertainment_configuration/{AREA}")).map(|(_, _, b, _)| b["action"].as_str().unwrap().to_string()).collect()
        }

        /// The next thing heard on its stream.
        fn stream(&self) -> dtls::fake::Heard {
            self.streamed.lock().unwrap().recv_timeout(Duration::from_secs(10)).expect("something streamed")
        }
    }

    fn heard(open: &mut impl BufRead) -> Option<(String, String, Value)> {
        let (mut first, mut key, mut length) = (String::new(), String::new(), 0);
        open.read_line(&mut first).ok().filter(|n| *n > 0)?;
        loop {
            let mut l = String::new();
            open.read_line(&mut l).ok()?;
            match l.trim_end().split_once(": ") {
                Some(("hue-application-key", v)) => key = v.into(),
                Some(("Content-Length", v)) => length = v.parse().unwrap(),
                Some(_) => {}
                None => break,
            }
        }
        let mut body = vec![0; length];
        open.read_exact(&mut body).ok()?;
        Some((first.trim_end().trim_end_matches(" HTTP/1.1").into(), key, parse(&body)))
    }

    fn answer(line: &str, key: &str, pressed: &AtomicBool, busy: &AtomicBool, taken: &AtomicBool) -> (u16, String) {
        let area = serde_json::json!({
            "id": AREA, "metadata": { "name": "Stage" }, "status": "active",
            "active_streamer": { "rid": if taken.load(Ordering::Relaxed) { "another" } else { "app-1" }, "rtype": "auth_v1" },
            "channels": [
                { "channel_id": 0, "members": [{ "service": { "rid": "ent-c", "rtype": "entertainment" }, "index": 0 }] },
                { "channel_id": 1, "members": [{ "service": { "rid": "ent-gone", "rtype": "entertainment" }, "index": 0 }] },
            ],
        });
        let (status, body) = match line {
            "GET /api/0/config" => (200, serde_json::json!({ "name": "Stage left", "bridgeid": "001788FFFE000001" })),
            "POST /api" if !pressed.swap(true, Ordering::Relaxed) => (200, serde_json::json!([{ "error": { "type": 101, "address": "", "description": "link button not pressed" } }])),
            "POST /api" => (200, serde_json::json!([{ "success": { "username": "secret", "clientkey": CLIENT_KEY } }])),
            _ if key != "secret" => (403, Value::Null),
            _ if busy.swap(false, Ordering::Relaxed) => (429, Value::Null),
            "GET /clip/v2/resource/light" => (
                200,
                serde_json::json!({ "errors": [], "data": [
                    { "id": "w", "metadata": { "name": "Lamp" }, "dimming": {}, "color_temperature": { "mirek_schema": { "mirek_minimum": 153, "mirek_maximum": 454 } } },
                    { "id": "c", "owner": { "rid": "dev-c", "rtype": "device" }, "metadata": { "name": "Floor" }, "dimming": {}, "color_temperature": {}, "color": {} },
                    { "id": "dead", "metadata": { "name": "Porch" }, "dimming": {} },
                    { "id": "plug", "metadata": { "name": "Plug" }, "on": { "on": true } },
                ] }),
            ),
            "GET /clip/v2/resource/entertainment_configuration" => (200, serde_json::json!({ "errors": [], "data": [area] })),
            // One that does not name its light, which is its device's.
            "GET /clip/v2/resource/entertainment" => (200, serde_json::json!({ "errors": [], "data": [{ "id": "ent-c", "owner": { "rid": "dev-c", "rtype": "device" } }] })),
            l if l == format!("GET /clip/v2/resource/entertainment_configuration/{AREA}") => (200, serde_json::json!({ "errors": [], "data": [area] })),
            "PUT /clip/v2/resource/light/dead" => (207, serde_json::json!({ "errors": [{ "description": "device (light) is not reachable" }] })),
            _ => (200, serde_json::json!({ "errors": [], "data": [] })),
        };
        (status, body.to_string())
    }

    fn until(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !f() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn paired(fake: &Fake) -> Bridge {
        fake.pressed.store(true, Ordering::Relaxed);
        pair(parse_host(&fake.host).unwrap(), &fake.host, &AtomicBool::new(false), || {}).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn a_bridge_is_paired_once_its_button_is_pressed() {
        let fake = Fake::start();
        let pairing = Pairing::start(&format!(" {} ", fake.host)).unwrap_or_else(|e| panic!("{e}"));
        until("waits for the button", || pairing.progress() == Progress::Button);
        until("is paired", || matches!(pairing.progress(), Progress::Done(_)));
        let Progress::Done(b) = pairing.progress() else { unreachable!() };
        assert_eq!((b.id.as_str(), b.name.as_str(), b.host.as_str(), b.key.as_str(), b.certificate.len()), ("001788fffe000001", "Stage left", fake.host.as_str(), "secret", 64));
        assert_eq!((b.client_key.as_str(), b.area), (CLIENT_KEY, None));
        let asked = fake.asked.lock().unwrap();
        assert_eq!(asked.last().unwrap().2["generateclientkey"], true, "asks for a key to stream with");
        assert!(Pairing::start("bridge").is_err(), "an IP address, so no name is looked up");
    }

    #[test]
    fn lights_are_listed_and_sent_their_latest_state_no_faster_than_the_bridge_takes() {
        let fake = Fake::start();
        let changed = Arc::new(AtomicBool::new(false));
        let link = Link::start(paired(&fake), changed.clone());
        until("lists its lights", || link.lights().len() == 3);
        assert!(changed.load(Ordering::Relaxed));
        let kinds: Vec<_> = link.lights().into_iter().map(|l| (l.name, l.kind)).collect();
        assert_eq!(kinds, [("Floor".to_string(), Kind::Color), ("Lamp".into(), Kind::Ambiance), ("Porch".into(), Kind::White)], "by name, without the plug");
        // A fade of two lights, at the console's rate.
        let state = |i: f64, part: (Hue, f64)| State::of(&[(Hue::Brightness, i), part]);
        let full = [("c".to_string(), state(1.0, (Hue::Red, 1.0))), ("w".to_string(), state(1.0, (Hue::Temperature, 0.0)))];
        for i in 1..=40 {
            let l = i as f64 / 40.0;
            link.set([("c".to_string(), state(l, (Hue::Red, 1.0))), ("w".to_string(), state(l, (Hue::Temperature, 0.0)))].into());
            std::thread::sleep(Duration::from_millis(25));
        }
        until("both end at full", || ["c", "w"].iter().all(|l| fake.puts(l).last().is_some_and(|(b, _)| b["dimming"]["brightness"] == 100.0)));
        let (c, w) = (fake.puts("c"), fake.puts("w"));
        assert!((3..=8).contains(&c.len()) && (3..=8).contains(&w.len()), "they take turns: {} and {}", c.len(), w.len());
        assert_eq!(c[1].0["dynamics"]["duration"], 200, "each step lasts until the light's next turn");
        assert_eq!(c.last().unwrap().0["color"], serde_json::json!({ "xy": { "x": 0.6401, "y": 0.33 } }));
        assert_eq!(w.last().unwrap().0["color_temperature"]["mirek"], 454, "kept to the whites it makes");
        // Nothing changes: nothing is sent.
        let before = fake.asked.lock().unwrap().len();
        link.set(full.into());
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(fake.asked.lock().unwrap().len(), before);
        // Told it is too busy, the console tries again.
        fake.busy.store(true, Ordering::Relaxed);
        link.set([("c".to_string(), State::default())].into());
        until("goes off", || fake.puts("c").len() == c.len() + 2);
        assert_eq!(fake.puts("c").last().unwrap().0["on"]["on"], false);
        assert_eq!(link.problem(), None);
    }

    #[test]
    fn an_entertainment_areas_lights_are_streamed_and_the_rest_sent_one_at_a_time() {
        use dtls::fake::Heard;
        let fake = Fake::start();
        let bridge = Bridge { area: Some(AREA.into()), ..paired(&fake) };
        let changed = Arc::new(AtomicBool::new(false));
        let link = Link::start_streaming_to(bridge.clone(), changed.clone(), fake.stream_port);
        let red = State::of(&[(Hue::Brightness, 1.0), (Hue::Red, 1.0)]);
        link.set([("c".to_string(), red), ("w".to_string(), State { brightness: 254, color: None })].into());
        until("streams", || link.is_streaming());
        assert_eq!(link.areas(), [Area { id: AREA.into(), name: "Stage".into(), channels: vec![(0, "c".into())] }], "without the channel that is no light's");
        assert_eq!(fake.stream(), Heard::Connected);
        let Heard::Data(first) = fake.stream() else { panic!("a message") };
        assert_eq!((&first[..9], &first[16..52]), (&b"HueStream"[..], AREA.as_bytes()));
        assert_eq!(first[52..], [0, 0xa3, 0xdd, 0x54, 0x7b, 0xff, 0xff], "channel 0: red, at full");
        // It keeps coming, 50 times a second, counted.
        let Heard::Data(second) = fake.stream() else { panic!("another") };
        assert_eq!(second[11], first[11].wrapping_add(1));
        let begun = Instant::now();
        for _ in 0..25 {
            fake.stream();
        }
        assert!((300..900).contains(&begun.elapsed().as_millis()), "{:?}", begun.elapsed());
        // A change is in the next message or two, not a turn away.
        link.set([("c".to_string(), State::default()), ("w".to_string(), State { brightness: 254, color: None })].into());
        let changed_at = Instant::now();
        until("goes dark", || matches!(fake.stream(), Heard::Data(m) if m[57..] == [0, 0]));
        assert!(changed_at.elapsed() < Duration::from_millis(200));
        // The light outside the area is sent the ordinary way, and the one
        // in it is not.
        until("the other is sent", || fake.puts("w").len() == 1);
        assert!(fake.puts("c").is_empty());
        assert_eq!((fake.actions(), link.problem()), (vec!["start".to_string()], None));

        // Another app takes the area: the console says so, leaves that
        // app's stream be, and sends its light one at a time meanwhile.
        fake.taken.store(true, Ordering::Relaxed);
        until("notices", || link.problem().is_some_and(|p| p.contains("another app")));
        assert!(!link.is_streaming());
        until("the stream closes", || fake.stream() == Heard::Closed);
        until("its light is sent the ordinary way", || fake.puts("c").len() == 1);
        assert_eq!(fake.actions(), ["start"], "not stopped: it is not this console's any more");

        // Set to stream to nothing, it stops trying.
        link.set_area(None);
        until("no problem", || link.problem().is_none());

        // Streaming again, then not: the bridge is told to stop.
        fake.taken.store(false, Ordering::Relaxed);
        link.set_area(Some(AREA.into()));
        until("streams again", || link.is_streaming());
        link.set_area(None);
        until("stops", || fake.actions() == ["start", "start", "stop"]);
        until("and says so", || !link.is_streaming());

        // One paired before it gave keys for streaming cannot be streamed to.
        let old = Link::start_streaming_to(Bridge { client_key: String::new(), ..bridge }, Arc::default(), fake.stream_port);
        until("says how to", || old.problem().is_some_and(|p| p.contains("pair it again")));
    }

    #[test]
    fn a_light_or_a_bridge_not_reached_says_so() {
        let fake = Fake::start();
        let bridge = paired(&fake);
        let link = Link::start(bridge.clone(), Arc::default());
        link.set([("dead".to_string(), State { brightness: 254, color: None }), ("c".to_string(), State { brightness: 254, color: None })].into());
        until("the light's problem shows", || link.problem().as_deref() == Some("Porch: device (light) is not reachable"));
        until("the others go on", || fake.puts("c").len() == 1);
        link.set([("gone".to_string(), State::default())].into());
        until("a light that is not there", || link.problem().as_deref() == Some("a patched light is not on this bridge"));
        let stranger = Link::start(Bridge { key: "old".into(), ..bridge.clone() }, Arc::default());
        until("a key it does not know", || stranger.problem().is_some_and(|p| p.contains("pair it again")));
        // Another device at its address is not given the key.
        let other = Fake::start();
        let moved = Link::start(Bridge { host: other.host.clone(), ..bridge }, Arc::default());
        until("another certificate", || moved.problem().is_some_and(|p| p.contains("certificate")));
        assert!(other.asked.lock().unwrap().is_empty());
    }
}
