use std::path::Path;
use std::time::Duration;

use iced::futures::channel::mpsc::Sender;
use iced::futures::{FutureExt as _, SinkExt as _, Stream, StreamExt as _};
use serde::Deserialize;
use zbus::message::Type;
use zbus::proxy::MethodFlags;
use zbus::{Connection, MatchRule, MessageStream, Proxy};

use crate::vcard::{Card, Kind};

const BUS_NAME: &str = "org.glide.Phone";
const OBJECT: &str = "/org/glide/Phone";
const INTERFACE: &str = "org.glide.Phone";
const DBUS: &str = "org.freedesktop.DBus";
const TIMEOUT: Duration = Duration::from_secs(5);
/// The battery and the signal of a phone send the same signal, often several at once.
const REFRESH_GAP: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Phone {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pair_state: String,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub can_dial: bool,
    #[serde(default)]
    pub can_sms: bool,
}

impl Phone {
    /// The folder glide-phone keeps the contacts of this phone in.
    #[must_use]
    pub fn folder(&self) -> String {
        let safe = self.id.chars().filter(|c| c.is_ascii_alphanumeric() || "_-".contains(*c)).take(64);
        format!("glide-phone-{}", safe.collect::<String>())
    }
}

/// The paired phones the service answered with. A service that does not know `can_dial` and `can_sms` cannot do either.
#[must_use]
pub fn paired(json: &str) -> Vec<Phone> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(json).unwrap_or_default();
    entries
        .into_iter()
        .filter_map(|entry| serde_json::from_value::<Phone>(entry).ok())
        .filter(|phone| phone.pair_state == "Paired")
        .map(|phone| Phone {
            can_dial: phone.connected && phone.can_dial,
            can_sms: phone.connected && phone.can_sms,
            ..phone
        })
        .collect()
}

/// The phones glide-phone has on file, for when its service is not running.
fn on_file(config: &Path) -> Vec<Phone> {
    #[derive(Deserialize)]
    struct Saved {
        name: String,
    }
    #[derive(Deserialize)]
    struct Config {
        #[serde(default)]
        paired_devices: std::collections::BTreeMap<String, Saved>,
    }
    let Some(config) = std::fs::read(config).ok().and_then(|text| serde_json::from_slice::<Config>(&text).ok()) else {
        return Vec::new();
    };
    let phone = |(id, Saved { name })| Phone {
        id,
        name,
        pair_state: String::new(),
        connected: false,
        can_dial: false,
        can_sms: false,
    };
    config.paired_devices.into_iter().map(phone).collect()
}

fn saved() -> Vec<Phone> {
    glide_config::xdg_path("glide", "phone.json").map(|config| on_file(&config)).unwrap_or_default()
}

/// Asks the service if it runs; it is never started for this.
async fn call<B, R>(bus: &Connection, method: &str, body: &B) -> zbus::Result<R>
where
    B: serde::Serialize + zbus::DynamicType,
    R: for<'d> zbus::wire::DynamicDeserialize<'d>,
{
    let service = Proxy::new(bus, BUS_NAME, OBJECT, INTERFACE).await?;
    let answer = service.call_with_flags(method, MethodFlags::NO_AUTO_START, body).await?;
    answer.ok_or(zbus::Error::InvalidReply)
}

async fn connect() -> zbus::Result<Connection> {
    zbus::connection::Builder::session().method_timeout(TIMEOUT).build().await
}

async fn signals(bus: &Connection) -> zbus::Result<impl Stream<Item = ()> + Unpin + use<>> {
    let rule = || MatchRule::builder().msg_type(Type::Signal);
    let changed = rule().interface(INTERFACE).path(OBJECT).member("StateChanged").build()?;
    let owner = rule().sender(DBUS).interface(DBUS).member("NameOwnerChanged").arg(0, BUS_NAME).build()?;
    let changed = MessageStream::for_match_rule(changed, bus, None).await?;
    let owner = MessageStream::for_match_rule(owner, bus, None).await?;
    Ok(iced::futures::stream::select(changed, owner).map(|_| ()))
}

async fn follow(bus: &Connection, saved: fn() -> Vec<Phone>, mut out: Sender<Vec<Phone>>) -> zbus::Result<()> {
    let mut signals = signals(bus).await?;
    let mut known = None;
    loop {
        let phones =
            call::<_, String>(bus, "ListDevicesJson", &()).await.map_or_else(|_| saved(), |json| paired(&json));
        if known.as_ref() != Some(&phones) {
            known = Some(phones.clone());
            if out.send(phones).await.is_err() {
                return Ok(());
            }
        }
        if signals.next().await.is_none() {
            return Ok(());
        }
        tokio::time::sleep(REFRESH_GAP).await;
        while signals.next().now_or_never().flatten().is_some() {}
    }
}

/// The paired phones now, and again whenever something about them changes.
pub fn changes() -> impl Stream<Item = Vec<Phone>> {
    iced::stream::channel(1, async |mut out: Sender<Vec<Phone>>| {
        let followed = async { follow(&connect().await?, saved, out.clone()).await };
        if followed.await.is_err() {
            let _ = out.send(saved()).await;
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Dial,
    Sms,
}

async fn ask_on(bus: &Connection, request: Request, device: &str, number: &str) -> zbus::Result<bool> {
    let method = match request {
        Request::Dial => "Dial",
        Request::Sms => "ComposeSms",
    };
    call(bus, method, &(device, number)).await
}

/// Whether the phone took it.
pub async fn ask(request: Request, device: String, number: String) -> bool {
    let asked = async { ask_on(&connect().await?, request, &device, &number).await };
    asked.await.unwrap_or(false)
}

/// What the service takes: it refuses anything else.
fn dialable(number: &str) -> bool {
    number.len() <= 64
        && number.contains(|c: char| c.is_ascii_digit())
        && number.chars().all(|c| c.is_ascii_digit() || " +()-.*#,".contains(c))
}

/// The numbers to write to or call, the likeliest first: the first mobile one, or else the first.
#[must_use]
pub fn numbers(card: &Card) -> Vec<&str> {
    let usable = || card.numbers.iter().filter(|number| dialable(&number.number));
    let best = usable().find(|number| number.kind == Kind::Mobile).or_else(|| usable().next());
    let others = usable().filter(|number| best.is_none_or(|best| *number != best));
    best.into_iter().chain(others).map(|number| number.number.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcard::Number;

    #[test]
    fn only_paired_phones_count_and_what_they_can_do_needs_a_connection() {
        let phones = paired(
            r#"[
                {"id":"a b/1","name":"Pixel 6","pair_state":"Paired","connected":true,"can_dial":true,"can_sms":true,"battery":80},
                {"id":"tab","name":"Galaxy Tab","pair_state":"Paired","connected":false,"can_dial":true,"can_sms":true},
                {"id":"old","name":"Old","pair_state":"Paired","connected":true},
                {"id":"new","name":"New","pair_state":"RequestedByPeer","connected":true},
                {"name":"no id"}, 7
            ]"#,
        );
        let seen: Vec<_> =
            phones.iter().map(|phone| (phone.name.as_str(), phone.connected, phone.can_dial, phone.can_sms)).collect();
        assert_eq!(
            seen,
            [("Pixel 6", true, true, true), ("Galaxy Tab", false, false, false), ("Old", true, false, false)]
        );
        assert_eq!(phones[0].folder(), "glide-phone-ab1");
        assert!(paired("nonsense").is_empty() && paired("{}").is_empty());
    }

    #[test]
    fn without_the_service_the_paired_phones_come_from_its_file_as_not_connected() {
        let file = std::env::temp_dir().join(format!("glide-contacts-phones-{}.json", std::process::id()));
        std::fs::write(
            &file,
            r#"{"device_id":"x","paired_devices":{"p6":{"id":"p6","name":"Pixel 6","last_seen":1}}}"#,
        )
        .unwrap();
        let phones = on_file(&file);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(phones.len(), 1);
        assert_eq!((phones[0].name.as_str(), phones[0].connected, phones[0].can_sms), ("Pixel 6", false, false));
        assert_eq!(on_file(&file), []);
    }

    #[test]
    fn the_mobile_number_comes_first_and_unusable_ones_are_left_out() {
        let card = |numbers: &[(&str, Kind)]| Card {
            numbers: numbers.iter().map(|(number, kind)| Number { number: (*number).into(), kind: *kind }).collect(),
            ..Card::default()
        };
        let (work, mobile) = (("+380 00 987 65 43", Kind::Work), ("+380 00 123 45 67", Kind::Mobile));
        assert_eq!(numbers(&card(&[work, mobile])), [mobile.0, work.0]);
        assert_eq!(numbers(&card(&[work, ("0 800 1", Kind::Other)])), [work.0, "0 800 1"]);
        assert_eq!(numbers(&card(&[("call me", Kind::Mobile), ("+", Kind::Mobile), work])), [work.0]);
        assert_eq!(numbers(&card(&[("1;rm", Kind::Mobile), (&"1".repeat(65), Kind::Mobile)])), [""; 0]);
    }

    /// A bus that knows no service files, so that nothing a test does can start an installed program.
    struct PrivateBus {
        daemon: std::process::Child,
        config: std::path::PathBuf,
        address: String,
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
            let _ = std::fs::remove_file(&self.config);
        }
    }

    impl PrivateBus {
        fn start() -> Option<Self> {
            let config = std::env::temp_dir().join(format!("glide-contacts-bus-{}.conf", std::process::id()));
            let rules = concat!(
                "<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth>",
                "<policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>",
                "<allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>"
            );
            std::fs::write(&config, rules).unwrap();
            let mut daemon = std::process::Command::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .args(["--nofork", "--print-address=1"])
                .stdout(std::process::Stdio::piped())
                .spawn()
                .inspect_err(|err| eprintln!("no dbus-daemon ({err}); skipping"))
                .ok()?;
            let mut address = String::new();
            let out = std::io::BufReader::new(daemon.stdout.take()?);
            std::io::BufRead::read_line(&mut { out }, &mut address).unwrap();
            assert!(!address.is_empty(), "the private bus did not start");
            Some(Self { daemon, config, address: address.trim().to_string() })
        }
    }

    struct Fake {
        json: std::sync::Arc<std::sync::Mutex<String>>,
    }

    #[zbus::interface(name = "org.glide.Phone")]
    impl Fake {
        fn list_devices_json(&self) -> String {
            self.json.lock().unwrap().clone()
        }

        fn dial(&self, device: &str, number: &str) -> bool {
            self.json.lock().unwrap().contains(device) && number == "+380 00 123 45 67"
        }
    }

    #[test]
    fn the_phones_follow_the_service_as_it_comes_changes_and_goes() {
        let Some(private) = PrivateBus::start() else { return };
        let on_the_bus = || zbus::connection::Builder::address(private.address.as_str()).build();
        let phones = |connected: bool| {
            format!(r#"[{{"id":"p6","name":"Pixel 6","pair_state":"Paired","connected":{connected},"can_dial":true}}]"#)
        };
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let client = on_the_bus().await.unwrap();
            let (out, mut seen) = iced::futures::channel::mpsc::channel(1);
            let followed = client.clone();
            let _follower = tokio::spawn(async move { follow(&followed, Vec::new, out).await });
            let mut next = async || {
                let phones = tokio::time::timeout(Duration::from_secs(20), seen.next()).await.expect("news").unwrap();
                phones.iter().map(|phone| (phone.connected, phone.can_dial, phone.can_sms)).collect::<Vec<_>>()
            };
            assert_eq!(next().await, [], "without the service only what is on file");
            assert!(ask_on(&client, Request::Dial, "p6", "1").await.is_err());

            let json = std::sync::Arc::new(std::sync::Mutex::new(phones(true)));
            let service = on_the_bus().await.unwrap();
            service.object_server().at(OBJECT, Fake { json: json.clone() }).await.unwrap();
            service.request_name(BUS_NAME).await.unwrap();
            assert_eq!(next().await, [(true, true, false)]);
            assert!(ask_on(&client, Request::Dial, "p6", "+380 00 123 45 67").await.unwrap());
            assert!(ask_on(&client, Request::Sms, "p6", "1").await.is_err(), "an older service");

            *json.lock().unwrap() = phones(false);
            service.emit_signal(None::<()>, OBJECT, INTERFACE, "StateChanged", &()).await.unwrap();
            assert_eq!(next().await, [(false, false, false)]);

            service.release_name(BUS_NAME).await.unwrap();
            assert_eq!(next().await, []);
        });
    }
}
