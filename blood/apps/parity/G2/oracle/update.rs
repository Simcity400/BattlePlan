use crate::feed::{self, OfferError, Package, Release};
use serde_json::{Value, json};

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn release(found: &Release) -> Value {
    json!({ "version": found.version, "releases": found.releases, "unlisted": found.unlisted, "older": found.older, "url": found.url, "signature": found.signature, "sha256": found.sha256.map(|digest| hex(&digest)), "bytes": found.bytes })
}

pub fn package(system: &str, floor: Option<&str>) -> Package {
    let (key, named, digest) = match system {
        "appimage" => ("appimage-x86_64", "AppImage", true),
        "deb" => ("deb-amd64", "Debian package", true),
        _ => ("windows-x86_64", "Windows build", false),
    };
    Package { key, named, digest, floor: floor.map(|floor| semver::Version::parse(floor).unwrap()) }
}

fn case(asks: &Value) -> Value {
    match text(asks, "do") {
        "version" => match semver::Version::parse(text(asks, "text")) {
            Ok(version) => json!([version.major, version.minor, version.patch, version.pre.as_str(), version.build.as_str(), version.to_string()]),
            Err(error) => json!(error.to_string()),
        },
        "order" => match (semver::Version::parse(text(asks, "a")), semver::Version::parse(text(asks, "b"))) {
            (Ok(a), Ok(b)) => json!(a.cmp(&b) as i8),
            _ => Value::Null,
        },
        "offer" => {
            let current = semver::Version::parse(text(asks, "current")).unwrap();
            match feed::parse_offer(text(asks, "body").as_bytes(), &package(text(asks, "system"), asks["floor"].as_str()), &current, asks["switching"] == true, asks["loopback"] == true) {
                Ok(found) => json!({ "offer": found.as_ref().map(release) }),
                Err(OfferError::NoStableRelease) => json!("none"),
                Err(OfferError::Feed(why)) => json!({ "feed": why }),
                Err(OfferError::Incompatible { version, min_native }) => json!({ "incompatible": version, "floor": min_native }),
            }
        }
        "verify" => {
            use base64::{Engine, engine::general_purpose::STANDARD};
            let held = &asks["release"];
            let digest = held["sha256"].as_str().map(|digest| {
                let mut out = [0_u8; 32];
                for (at, byte) in out.iter_mut().enumerate() {
                    *byte = u8::from_str_radix(&digest[at * 2..at * 2 + 2], 16).unwrap();
                }
                out
            });
            let release = Release { version: text(held, "version").into(), releases: Vec::new(), unlisted: false, older: false, url: String::new(), signature: text(held, "signature").into(), sha256: digest, bytes: held["bytes"].as_u64() };
            match crate::verify::package(text(asks, "key"), &release, &STANDARD.decode(text(asks, "package")).unwrap()) {
                Ok(()) => json!("trusted"),
                Err(why) => json!({ "refused": why }),
            }
        }
        "base64" => {
            use base64::{Engine, engine::general_purpose::STANDARD};
            json!(STANDARD.decode(text(asks, "text")).ok().map(|bytes| hex(&bytes)))
        }
        "channel" => {
            let folder = std::env::temp_dir().join(format!("g2-oracle-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(crate::path_in(&folder), text(asks, "text")).unwrap();
            let said = match crate::load_in(&folder) {
                Ok(channel) => json!(channel),
                Err(why) => json!({ "refused": why.replace(&folder.display().to_string(), "FOLDER") }),
            };
            std::fs::remove_dir_all(&folder).unwrap();
            said
        }
        "save" => {
            let mut held = Vec::new();
            let _ = crate::save_in(std::path::Path::new("x"), if text(asks, "channel") == "nightly" { crate::Channel::Nightly } else { crate::Channel::Stable }, |path, bytes| {
                held.push(path.display().to_string());
                held.push(String::from_utf8(bytes.to_vec()).unwrap());
                Ok(None)
            });
            json!(held)
        }
        "allowed" => json!([feed::allowed_url(text(asks, "url"), true), feed::allowed_url(text(asks, "url"), false)]),
        "label" => json!(crate::label::channel_label(text(asks, "text"))),
        "missing" => match crate::load_in(std::path::Path::new(text(asks, "folder"))) {
            Ok(channel) => json!(channel),
            Err(why) => json!({ "refused": why }),
        },
        other => panic!("no case is called {other}"),
    }
}

pub fn cases(from: &str, to: &str) {
    let lines: Vec<String> = std::fs::read_to_string(from).unwrap().split_terminator('\n').map(|line| case(&serde_json::from_str(line).unwrap()).to_string()).collect();
    std::fs::write(to, lines.join("\n") + "\n").unwrap();
}

struct Told(std::path::PathBuf);

impl Told {
    fn order(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.0.join(name)).ok()
    }
}

impl crate::Host for Told {
    fn install_blocked(&self) -> Option<String> {
        self.order("blocked")
    }
    fn busy(&self) -> Option<String> {
        self.order("busy")
    }
    fn install(&self, launch: crate::Launch) -> Result<(), String> {
        println!("host: install");
        drop(launch);
        self.order("refuse").map_or(Ok(()), Err)
    }
    fn close_for_update(&self) -> Result<(), String> {
        println!("host: close");
        self.order("closing").map_or(Ok(()), Err)
    }
    fn write_preference(&self, path: &std::path::Path, bytes: &[u8]) -> std::io::Result<Option<String>> {
        println!("host: write {} bytes", bytes.len());
        if let Some(why) = self.order("unwritable") {
            return Err(std::io::Error::other(why));
        }
        std::fs::write(path, bytes)?;
        Ok(self.order("warning"))
    }
}

fn shown(state: &crate::UpdateState) -> String {
    let mut value = serde_json::to_value(state).unwrap();
    if std::env::args().any(|word| word.contains("download")) {
        value["revision"] = Value::Null;
    }
    value["checkedAt"] = json!(state.checked_at.is_some());
    value["downloadPercent"] = json!(state.download_percent.is_some());
    value.to_string()
}

fn act(updates: &std::sync::Arc<crate::Updates>, folder: &std::path::Path, step: &str) -> Result<String, String> {
    let mut words = step.splitn(3, ' ');
    match (words.next().unwrap(), words.next(), words.next()) {
        ("check", ..) => updates.check().map(|state| shown(&state)),
        ("download", ..) => updates.download().map(|state| shown(&state)),
        ("install", ..) => updates.install().map(|()| "installed".into()),
        ("channel", Some(name), _) => updates.set_channel(if name == "nightly" { crate::Channel::Nightly } else { crate::Channel::Stable }).map(|state| shown(&state)),
        ("file", Some(name), Some(text)) => std::fs::write(folder.join(name), text).map(|()| "written".into()).map_err(|error| error.to_string()),
        ("file", Some(name), None) => std::fs::remove_file(folder.join(name)).map(|()| "gone".into()).map_err(|error| error.to_string()),
        ("wait", Some(seconds), None) => {
            std::thread::sleep(std::time::Duration::from_secs(seconds.parse().unwrap()));
            Ok("waited".into())
        }
        ("until", ..) => {
            let begun = std::time::Instant::now();
            while !shown(&updates.state()).contains(&step["until ".len()..]) {
                if begun.elapsed().as_secs() >= 60 {
                    return Err("it never came to that".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Ok("reached".into())
        }
        ("beside", ..) => {
            let (one, other) = step["beside ".len()..].split_once('|').unwrap();
            std::thread::scope(|scope| {
                let first = scope.spawn(|| act(updates, folder, one));
                std::thread::sleep(std::time::Duration::from_millis(700));
                let second = act(updates, folder, other);
                Ok(format!("{second:?} beside {:?}", first.join().unwrap()))
            })
        }
        _ => Ok(shown(&updates.state())),
    }
}

pub fn updates(folder: &str, steps: &[String], polls: bool) {
    let folder = std::path::Path::new(folder);
    println!("disabled {:?}", crate::Build::current().disabled());
    let last = std::sync::Mutex::new((String::new(), 0));
    let service = crate::prepare_unserved(crate::Role::Dashboard, std::sync::Arc::new(Told(folder.to_owned())), folder.to_owned());
    let publish = move |state: crate::UpdateState| {
        let mut last = last.lock().unwrap();
        assert!(state.revision > last.1);
        last.1 = state.revision;
        let line = shown(&state);
        if line != last.0 {
            println!("told {line}");
            last.0 = line;
        }
    };
    let updates = if polls { service.start(publish) } else { service.start_manual(publish) }.unwrap();
    println!("begins {}", shown(&updates.state()));
    for step in steps {
        let said = act(&updates, folder, step);
        println!("{step}: {said:?}");
    }
}

pub fn texts() {
    println!("{} {} {}", crate::app_name(), crate::recorder_name(), crate::current_version());
    for build in [crate::Build::Stable, crate::Build::Nightly, crate::Build::Development] {
        println!("{:?} {:?}", build.disabled(), build.channel().name());
    }
    for base in [None, Some("https://a/b"), Some("https://a/b//"), Some("http://a"), Some("http://127.0.0.1:1/"), Some("")] {
        for loopback in [true, false] {
            for channel in [crate::Channel::Stable, crate::Channel::Nightly] {
                println!("{:?}", crate::feed_url(base, channel, loopback));
            }
        }
    }
    println!("{}", feed::PUBLIC_KEY);
}

#[cfg(windows)]
pub fn stage(folder: &str, version: &str, package: &str) {
    let bytes = std::fs::read(package).unwrap();
    match crate::os::stage_for_tests(std::path::Path::new(folder), version, &bytes) {
        Ok(path) => println!("staged {}", path.replace(folder, "FOLDER").replace(&std::process::id().to_string(), "PID")),
        Err(why) => println!("refused {}", why.replace(folder, "FOLDER")),
    }
}

#[cfg(windows)]
pub fn control(name: &str, folder: &str) {
    let server = crate::control::serve_pipe(name, std::sync::Arc::new(Told(folder.into()))).map_err(|error| error.to_string());
    println!("serves {}", server.as_ref().err().cloned().unwrap_or_default());
    std::io::stdin().read_line(&mut String::new()).unwrap();
    if let Ok(server) = server {
        server.stop();
    }
    println!("stopped");
}
#[cfg(windows)]
pub fn query(name: &str) {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    println!("{:?}", crate::control::query_pipe(&wide, "The app"));
}
