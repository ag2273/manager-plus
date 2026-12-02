use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use manager_core::file_lock::{self, LockInfo, Me};
use manager_core::licence::{Licensing, LICENCE_PUBLIC_KEY};
use manager_core::updates::{check_update, UpdateCheck, UPDATE_PUBLIC_KEY};
use manager_core::users::Credentials;
use manager_core::{Business, BusinessError, BusinessSettings};
use manager_lan::discovery::{self, Advertiser, FoundServer};
use manager_lan::protocol::DEFAULT_PORT;
use manager_lan::{certificate, server, RemoteBusiness, RunningServer};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

const MAX_RECENT: usize = 8;
const THEMES: [&str; 4] = ["calm", "sage", "sand", "night"];

/** The open business file, signed out, and the same business acting for the signed-in user. */
#[derive(Default)]
pub struct State {
    open: Mutex<Open>,
    /** The last answer from the update server, for the screens' banner. */
    last_update: Mutex<Option<UpdateCheck>>,
}

#[derive(Default)]
struct Open {
    file: Option<Business>,
    /** The signed-in business; `None` with `current_is_file` when the file itself was just created signed in. */
    current: Option<Business>,
    current_is_file: bool,
    path: Option<String>,
    /** Another PC that had the open file when this one opened it. */
    elsewhere: Option<LockInfo>,
    /** The business on another PC, when this one is a client (ADR 0002). */
    remote: Option<Arc<RemoteBusiness>>,
    /** This PC serving its open file to others. */
    serving: Option<Serving>,
    /** This PC's licence, read once the app's data folder is known. */
    licensing: Option<Arc<Licensing>>,
}

struct Serving {
    server: RunningServer,
    _announcing: Option<Advertiser>,
}

impl Open {
    fn current(&self) -> Option<&Business> {
        if self.current_is_file {
            self.file.as_ref()
        } else {
            self.current.as_ref()
        }
    }

    /** Applies this PC's licence to the file it holds: read-only without one, and the number of users. */
    fn apply_licence(&self) {
        if let (Some(file), None, Some(licensing)) = (&self.file, &self.remote, &self.licensing) {
            file.set_licence_limits(licensing.limits(chrono::Utc::now()));
        }
    }
}

/** This PC in the lock file next to the open business file. */
fn me() -> Me {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "unknown".into());
    Me {
        host,
        pid: std::process::id(),
    }
}

/** The daily backup of the open file, and its lock kept fresh; failures are logged and tried again later. */
fn backup_if_due(open: &Open) {
    let Some(file) = &open.file else { return };
    match file.scheduled_backup(chrono::Utc::now()) {
        Ok(Some(done)) => println!("Backed up to {}", done.path),
        Ok(None) => {}
        Err(error) => eprintln!("Scheduled backup failed: {error}"),
    }
}

impl State {
    /** Once the window is up: reads this PC's licence, and asks for updates a little later. */
    pub fn start(&self, app: &AppHandle) {
        if let Ok(dir) = app.path().app_data_dir() {
            let _ = std::fs::create_dir_all(&dir);
            adopt_electron_data(&dir);
            self.open.lock().unwrap().licensing = Some(Arc::new(Licensing {
                store: Box::new(crate::licence::FileStore(dir.join("licence.json"))),
                client: Box::new(crate::licence::HttpLicenceClient {
                    server: crate::licence::server(),
                    app_version: app.package_info().version.to_string(),
                }),
                public_key_pem: LICENCE_PUBLIC_KEY.into(),
                machine: crate::licence::machine_fingerprint(&me().host),
            }));
        }
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(15));
            let _ = app.state::<State>().update_check(&app);
        });
    }

    fn licensing(&self) -> Option<Arc<Licensing>> {
        self.open.lock().unwrap().licensing.clone()
    }

    /** Asks our server for the newest release and whether this licence may install it. */
    fn update_check(&self, app: &AppHandle) -> Result<UpdateCheck, BusinessError> {
        let check = match crate::licence::fetch_manifest(&crate::licence::server())? {
            None => UpdateCheck::None,
            Some(signed) => {
                let licensing = self.licensing();
                check_update(
                    &signed,
                    UPDATE_PUBLIC_KEY,
                    &app.package_info().version.to_string(),
                    |date| {
                        licensing
                            .as_ref()
                            .is_some_and(|l| l.update_allowed(date, chrono::Utc::now()))
                    },
                )?
            }
        };
        *self.last_update.lock().unwrap() = Some(check.clone());
        Ok(check)
    }

    /** Every five minutes while the app runs: the lock, the licence, the daily backup and the ETA queue. */
    pub fn tick(&self) {
        let file = {
            let open = self.open.lock().unwrap();
            if let Some(path) = &open.path {
                file_lock::refresh_lock(path, &me(), chrono::Utc::now());
            }
            open.apply_licence();
            backup_if_due(&open);
            open.file.as_ref().map(Business::signed_out)
        };
        if let Some(file) = file {
            if let Err(error) = crate::eta::cycle(&file) {
                eprintln!("E-invoice sending failed: {error}");
            }
        }
    }

    /** Lets go of the open file's lock, stops serving and leaves any server when the app closes. */
    pub fn release(&self) {
        let mut open = self.open.lock().unwrap();
        open.serving = None;
        open.remote = None;
        if let Some(path) = &open.path {
            file_lock::release_lock(path, &me());
        }
        open.elsewhere = None;
    }
}

/** Postings that may queue an e-invoice or e-receipt, so the ETA cycle runs after them. */
const ETA_POSTINGS: [&str; 5] = [
    "postSalesInvoice",
    "postCreditNote",
    "postSale",
    "postCashSale",
    "returnSale",
];

/** E-invoice setup and sending happen on the PC that holds the file, by a manager. */
fn eta_manager(open: &Open) -> Option<&Business> {
    open.current()
        .filter(|b| open.remote.is_none() && b.current_user().is_some_and(|u| u.role == "manager"))
}

fn manager_only(what: &str) -> BusinessError {
    BusinessError::new(
        "restore_needs_manager",
        format!("Only a manager on the PC that holds the file {what}"),
    )
}

/** Seals the secret fields the screen typed, in place; an empty one keeps the saved secret. */
fn seal_fields(input: &mut Value, fields: &[&str]) -> Result<(), BusinessError> {
    for field in fields {
        let typed = input[*field]
            .as_str()
            .map(str::trim)
            .unwrap_or_default()
            .to_string();
        if let Some(object) = input.as_object_mut() {
            object.remove(*field);
        }
        if !typed.is_empty() {
            let sealed =
                crate::eta::seal(&typed).map_err(|e| BusinessError::new("unexpected", e))?;
            input[*field] = json!(sealed);
        }
    }
    Ok(())
}

/** What the Electron app kept, in its own data folder, until the Tauri app has its own. */
const ELECTRON_DATA: [&str; 5] = [
    "licence.json",
    "recent-files.json",
    "preferences.json",
    "network.json",
    "server",
];

/**
 * Takes over the Electron app's licence, recent files, preferences, known servers and server
 * certificate the first time this app starts on a PC that had it, so nothing needs doing again
 * and the other PCs still recognise this one.
 */
fn adopt_electron_data(dir: &std::path::Path) {
    let Some(old) = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Manager+")) else {
        return;
    };
    for name in ELECTRON_DATA {
        let (from, to) = (old.join(name), dir.join(name));
        if to.exists() || !from.exists() {
            continue;
        }
        if from.is_dir() {
            let _ = std::fs::create_dir_all(&to);
            if let Ok(entries) = std::fs::read_dir(&from) {
                for entry in entries.flatten() {
                    let _ = std::fs::copy(entry.path(), to.join(entry.file_name()));
                }
            }
        } else {
            let _ = std::fs::copy(&from, &to);
        }
    }
}

fn ok(value: Value) -> Value {
    json!({ "ok": true, "value": value })
}

fn failure(error: BusinessError) -> Value {
    let mut out = json!({ "ok": false, "code": error.code, "message": error.message });
    if let Some(amount) = error.amount {
        out["amount"] = json!(amount);
    }
    if let Some(detail) = error.detail {
        out["detail"] = json!(detail);
    }
    out
}

fn result(r: Result<Value, BusinessError>) -> Value {
    r.map(ok).unwrap_or_else(failure)
}

fn not_ported(channel: &str) -> Value {
    failure(BusinessError::new(
        "not_ported",
        format!("{channel} is not in the Tauri app yet"),
    ))
}

fn data_file(app: &AppHandle, name: &str) -> Option<PathBuf> {
    let dir = app.path().app_data_dir().ok()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(name))
}

fn read_json(app: &AppHandle, name: &str) -> Value {
    data_file(app, name)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null)
}

fn write_json(app: &AppHandle, name: &str, value: &Value) {
    if let Some(p) = data_file(app, name) {
        let _ = std::fs::write(p, value.to_string());
    }
}

fn recent(app: &AppHandle) -> Vec<String> {
    match read_json(app, "recent-files.json") {
        Value::Array(list) => list
            .into_iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect(),
        _ => vec![],
    }
}

fn remember_recent(app: &AppHandle, path: &str) {
    let mut list = vec![path.to_string()];
    list.extend(recent(app).into_iter().filter(|p| p != path));
    list.truncate(MAX_RECENT);
    write_json(app, "recent-files.json", &json!(list));
}

fn language(v: &Value) -> &'static str {
    if v.as_str() == Some("en") {
        "en"
    } else {
        "ar"
    }
}

/** This PC's preferences, each one checked; anything missing or odd is the default. */
fn preferences(app: &AppHandle) -> Value {
    let saved = read_json(app, "preferences.json");
    let theme = saved["theme"]
        .as_str()
        .filter(|t| THEMES.contains(t))
        .unwrap_or("calm");
    let printer = if saved["printer"].is_object() {
        saved["printer"].clone()
    } else {
        json!({ "kind": "none" })
    };
    let labels = if saved["labels"].is_object() {
        saved["labels"].clone()
    } else {
        json!({ "printer": "", "layout": { "kind": "roll", "widthMm": 38, "heightMm": 25 } })
    };
    json!({
        "theme": theme,
        "printer": printer,
        "labels": labels,
        "screenLanguage": language(&saved["screenLanguage"]),
        "documentLanguage": language(&saved["documentLanguage"]),
        "digits": if saved["digits"].as_str() == Some("arabic") { "arabic" } else { "western" },
    })
}

fn set_preferences(app: &AppHandle, changes: &Value) {
    let mut next = preferences(app);
    if let Some(t) = changes["theme"].as_str().filter(|t| THEMES.contains(t)) {
        next["theme"] = json!(t);
    }
    if changes["printer"].is_object() {
        next["printer"] = changes["printer"].clone();
    }
    if changes["labels"].is_object() {
        next["labels"] = changes["labels"].clone();
    }
    for key in ["screenLanguage", "documentLanguage"] {
        if !changes[key].is_null() {
            next[key] = json!(language(&changes[key]));
        }
    }
    if let Some(d) = changes["digits"].as_str() {
        next["digits"] = json!(if d == "arabic" { "arabic" } else { "western" });
    }
    write_json(app, "preferences.json", &next);
}

fn arg<T: serde::de::DeserializeOwned>(args: &[Value], i: usize) -> Result<T, BusinessError> {
    serde_json::from_value(args.get(i).cloned().unwrap_or(Value::Null))
        .map_err(|e| BusinessError::new("unexpected", format!("Argument {i}: {e}")))
}

/** Makes `business` the open file, closing the one before. */
fn switch_to(
    app: &AppHandle,
    open: &mut Open,
    business: Business,
    path: &str,
    signed_in: bool,
) -> Result<Value, BusinessError> {
    let settings = business.settings()?;
    open.serving = None;
    open.remote = None;
    if let Some(old) = open.current.take() {
        old.sign_out();
    }
    if let Some(old) = open.file.take() {
        old.close();
    }
    if let Some(old) = &open.path {
        file_lock::release_lock(old, &me());
    }
    open.file = Some(business);
    open.current_is_file = signed_in;
    open.path = Some(path.to_string());
    // A read-only folder gets no lock, but the file still opens.
    open.elsewhere = file_lock::take_lock(path, &me(), chrono::Utc::now());
    if let (Some(licensing), Some(file)) = (&open.licensing, &open.file) {
        let now = chrono::Utc::now();
        let started = file
            .started_at()
            .ok()
            .flatten()
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(&at).ok())
            .map_or(now, |at| at.with_timezone(&chrono::Utc));
        licensing.note_file(started, now);
    }
    open.apply_licence();
    backup_if_due(open);
    remember_recent(app, path);
    if let Some(serve) = read_network(app).serve.filter(|s| s.path == path) {
        if let Err(error) = start_serving(app, open, serve.port) {
            eprintln!("Serving the file failed: {error}");
        }
    }
    Ok(serde_json::to_value(settings).expect("settings serialize"))
}

// Server mode (ADR 0002)

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct NetworkFile {
    /** Certificate fingerprints pinned on first connect, by "host:port". */
    #[serde(default)]
    known_servers: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    last_server: Option<FoundServer>,
    /** The file this PC serves whenever it is open, and on which port. */
    #[serde(default)]
    serve: Option<Serve>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Serve {
    path: String,
    port: u16,
}

fn read_network(app: &AppHandle) -> NetworkFile {
    serde_json::from_value(read_json(app, "network.json")).unwrap_or_default()
}

fn write_network(app: &AppHandle, network: &NetworkFile) {
    write_json(
        app,
        "network.json",
        &serde_json::to_value(network).expect("serializes"),
    );
}

fn server_status(app: &AppHandle, open: &Open) -> Value {
    match &open.serving {
        Some(serving) => json!({
            "serving": true,
            "port": serving.server.port,
            "fingerprint": certificate::short_fingerprint(&serving.server.fingerprint),
            "addresses": discovery::lan_addresses(),
            "clients": serving.server.clients(),
        }),
        None => json!({
            "serving": false,
            "port": read_network(app).serve.map_or(DEFAULT_PORT, |s| s.port),
            "fingerprint": "",
            "addresses": discovery::lan_addresses(),
            "clients": 0,
        }),
    }
}

fn start_serving(app: &AppHandle, open: &mut Open, port: u16) -> Result<(), BusinessError> {
    let Some(file) = &open.file else {
        return Err(BusinessError::new(
            "sign_in_required",
            "No business is open",
        ));
    };
    open.serving = None;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| BusinessError::new("unexpected", e.to_string()))?
        .join("server");
    let host = me().host;
    let identity = certificate::load_or_create(&dir, &host)?;
    let running = server::start(file, &identity, "0.0.0.0", port)?;
    let announcing = discovery::advertise(&file.settings()?.name, &host, running.port);
    open.serving = Some(Serving {
        server: running,
        _announcing: announcing,
    });
    Ok(())
}

#[tauri::command]
pub async fn desktop(
    app: AppHandle,
    state: tauri::State<'_, State>,
    channel: String,
    args: Vec<Value>,
) -> Result<Value, ()> {
    let filter = ("Manager+ business", &["mplus"][..]);
    Ok(match channel.as_str() {
        "createBusiness" => {
            let made = (|| {
                let settings: BusinessSettings = arg(&args, 0)?;
                let manager: Credentials = arg(&args, 1)?;
                let name = if settings.name.trim().is_empty() {
                    "business".to_string()
                } else {
                    settings.name.trim().to_string()
                };
                // The end-to-end journeys answer the save dialog with this, as the Electron ones mock it.
                let path = match std::env::var("MANAGER_PLUS_E2E_SAVE_AS") {
                    Ok(path) => path,
                    Err(_) => {
                        let picked = app
                            .dialog()
                            .file()
                            .add_filter(filter.0, filter.1)
                            .set_file_name(format!("{name}.mplus"))
                            .blocking_save_file();
                        let Some(target) = picked else {
                            return Ok(Value::Null);
                        };
                        let path = target
                            .into_path()
                            .map_err(|e| BusinessError::new("unexpected", e.to_string()))?;
                        path.to_string_lossy().into_owned()
                    }
                };
                let business = Business::create(&path, &settings, &manager)?;
                switch_to(&app, &mut state.open.lock().unwrap(), business, &path, true)
            })();
            result(made)
        }
        "openBusiness" => {
            let opened = (|| {
                let given: Option<String> = arg(&args, 0)?;
                let path = match given {
                    Some(p) => p,
                    None => match app
                        .dialog()
                        .file()
                        .add_filter(filter.0, filter.1)
                        .blocking_pick_file()
                    {
                        None => return Ok(Value::Null),
                        Some(p) => p
                            .into_path()
                            .map_err(|e| BusinessError::new("unexpected", e.to_string()))?
                            .to_string_lossy()
                            .into_owned(),
                    },
                };
                let business = Business::open(&path)?;
                switch_to(
                    &app,
                    &mut state.open.lock().unwrap(),
                    business,
                    &path,
                    false,
                )
            })();
            result(opened)
        }
        "recentFiles" => json!(recent(&app)),
        "signIn" => {
            let remote = state.open.lock().unwrap().remote.clone();
            if let Some(remote) = remote {
                let signed = (|| {
                    let credentials: Credentials = arg(&args, 0)?;
                    let user = remote.sign_in(&credentials.name, &credentials.password)?;
                    Ok(serde_json::to_value(user).expect("user serializes"))
                })();
                return Ok(result(signed));
            }
            let mut open = state.open.lock().unwrap();
            let signed = (|| {
                let credentials: Credentials = arg(&args, 0)?;
                let Some(file) = &open.file else {
                    return Err(BusinessError::new("unexpected", "No business is open"));
                };
                let session = file.sign_in(&credentials.name, &credentials.password)?;
                let user = serde_json::to_value(session.current_user()).expect("user serializes");
                if let Some(old) = open.current.replace(session) {
                    old.sign_out();
                }
                open.current_is_file = false;
                Ok(user)
            })();
            result(signed)
        }
        "signOut" => {
            let mut open = state.open.lock().unwrap();
            // The file itself stays signed in when it was just created; only a sign-in made here ends.
            if let Some(old) = open.current.take() {
                old.sign_out();
            }
            open.current_is_file = false;
            let remote = open.remote.clone();
            drop(open);
            if let Some(remote) = remote {
                remote.sign_out();
            }
            Value::Null
        }
        "call" => {
            let open = state.open.lock().unwrap();
            let method: String = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let call_args: Vec<Value> = match args.get(1) {
                Some(Value::Array(a)) => a.clone(),
                _ => vec![],
            };
            if let Some(remote) = open.remote.clone() {
                drop(open);
                return Ok(result(remote.call(&method, &call_args)));
            }
            match open.current() {
                None => failure(BusinessError::new("sign_in_required", "Sign in first")),
                Some(business) => {
                    let done = business.call(&method, &call_args);
                    if done.is_ok() && ETA_POSTINGS.contains(&method.as_str()) {
                        if let Some(file) = open.file.as_ref().map(Business::signed_out) {
                            std::thread::spawn(move || {
                                if let Err(error) = crate::eta::cycle(&file) {
                                    eprintln!("E-invoice sending failed: {error}");
                                }
                            });
                        }
                    }
                    result(done)
                }
            }
        }
        "preferences" => preferences(&app),
        "setPreferences" => {
            set_preferences(&app, args.first().unwrap_or(&Value::Null));
            Value::Null
        }
        "fileStatus" => {
            let open = state.open.lock().unwrap();
            match (&open.path, &open.file) {
                (Some(path), Some(_)) => json!({
                    "path": path,
                    "syncFolder": file_lock::sync_folder(path),
                    "openElsewhere": open.elsewhere,
                }),
                _ => Value::Null,
            }
        }
        "connection" => {
            let open = state.open.lock().unwrap();
            match (&open.remote, &open.path, &open.file) {
                (Some(r), _, _) => {
                    json!({ "mode": "client", "host": r.host, "port": r.port, "name": r.hello.settings.name })
                }
                (None, Some(path), Some(_)) => json!({ "mode": "local", "path": path }),
                _ => json!({ "mode": "none" }),
            }
        }
        "discoverServers" => json!(discovery::discover(Duration::from_millis(1500))),
        "lastServer" => json!(read_network(&app).last_server),
        "serverStatus" => server_status(&app, &state.open.lock().unwrap()),
        "connectServer" => {
            let connected = (|| {
                let host: String = arg(&args, 0)?;
                let port: u16 = arg(&args, 1)?;
                let key = format!("{host}:{port}");
                let mut network = read_network(&app);
                let remote = RemoteBusiness::connect(
                    &host,
                    port,
                    network.known_servers.get(&key).map(String::as_str),
                )?;
                let settings = remote.hello.settings.clone();
                let mut open = state.open.lock().unwrap();
                open.serving = None;
                if let Some(old) = open.current.take() {
                    old.sign_out();
                }
                if let Some(old) = open.file.take() {
                    old.close();
                }
                if let Some(old) = open.path.take() {
                    file_lock::release_lock(&old, &me());
                }
                open.current_is_file = false;
                open.elsewhere = None;
                network
                    .known_servers
                    .insert(key, remote.fingerprint.clone());
                network.last_server = Some(FoundServer {
                    name: settings.name.clone(),
                    host,
                    port,
                });
                open.remote = Some(Arc::new(remote));
                write_network(&app, &network);
                Ok(serde_json::to_value(settings).expect("settings serialize"))
            })();
            result(connected)
        }
        "setServing" => {
            let set = (|| {
                let on: bool = arg(&args, 0)?;
                let port: f64 = arg::<Option<f64>>(&args, 1)?.unwrap_or(0.0);
                let mut open = state.open.lock().unwrap();
                let manager = open
                    .current()
                    .and_then(|b| b.current_user())
                    .is_some_and(|u| u.role == "manager");
                let Some(path) = open
                    .path
                    .clone()
                    .filter(|_| manager && open.remote.is_none())
                else {
                    return Err(BusinessError::new(
                        "not_allowed",
                        "Only a manager on the PC that holds the file can serve it",
                    ));
                };
                let chosen = if port.fract() == 0.0 && port > 1023.0 && port < 65536.0 {
                    port as u16
                } else {
                    DEFAULT_PORT
                };
                if on {
                    start_serving(&app, &mut open, chosen)?;
                } else {
                    open.serving = None;
                }
                let mut network = read_network(&app);
                network.serve = on.then_some(Serve { path, port: chosen });
                write_network(&app, &network);
                Ok(server_status(&app, &open))
            })();
            result(set)
        }
        "chooseFolder" => match app.dialog().file().blocking_pick_folder() {
            Some(folder) => match folder.into_path() {
                Ok(p) => json!(p.to_string_lossy()),
                Err(_) => Value::Null,
            },
            None => Value::Null,
        },
        "restoreBackup" => {
            let restored = (|| {
                let given: Option<String> = arg(&args, 0)?;
                {
                    let open = state.open.lock().unwrap();
                    let manager = open
                        .current()
                        .and_then(|b| b.current_user())
                        .is_some_and(|u| u.role == "manager");
                    if !manager || open.path.is_none() {
                        return Err(BusinessError::new(
                            "restore_needs_manager",
                            "Only a manager on the PC that holds the file can restore",
                        ));
                    }
                }
                let backup = match given {
                    Some(p) => p,
                    None => match app
                        .dialog()
                        .file()
                        .add_filter(filter.0, filter.1)
                        .blocking_pick_file()
                    {
                        None => return Ok(Value::Null),
                        Some(p) => p
                            .into_path()
                            .map_err(|e| BusinessError::new("unexpected", e.to_string()))?
                            .to_string_lossy()
                            .into_owned(),
                    },
                };
                let mut open = state.open.lock().unwrap();
                // The file may have closed, or the user changed, while the dialog was open.
                let still_manager = open
                    .current()
                    .and_then(|b| b.current_user())
                    .is_some_and(|u| u.role == "manager");
                let (Some(path), true) = (open.path.clone(), still_manager) else {
                    return Err(BusinessError::new(
                        "restore_needs_manager",
                        "Only a manager on the PC that holds the file can restore",
                    ));
                };
                // Clients would see the file change under them; serving starts again on the restored file.
                let served_on = open.serving.take().map(|s| s.server.port);
                let outcome = match open.current() {
                    Some(business) => business.restore(&backup),
                    None => Err(BusinessError::new("sign_in_required", "Sign in first")),
                };
                let restored = match outcome {
                    Ok(restored) => restored,
                    Err(error) => {
                        // The file is as it was: serve it again to the PCs that were using it.
                        if let Some(port) = served_on {
                            if let Err(e) = start_serving(&app, &mut open, port) {
                                eprintln!("Serving again after a failed restore failed: {e}");
                            }
                        }
                        return Err(error);
                    }
                };
                // The old handles now hold nothing; the restored file opens signed out.
                if let Some(old) = open.current.take() {
                    old.sign_out();
                }
                open.current_is_file = false;
                switch_to(&app, &mut open, restored, &path, false)
            })();
            result(restored)
        }
        "appVersion" => json!(app.package_info().version.to_string()),
        // A PC using another's file is covered by that server's licence.
        "licenceStatus" => {
            let open = state.open.lock().unwrap();
            match (&open.remote, &open.licensing) {
                (None, Some(licensing)) => {
                    serde_json::to_value(licensing.status(chrono::Utc::now())).expect("serializes")
                }
                _ => Value::Null,
            }
        }
        "activateLicence" => {
            let key: String = arg(&args, 0).unwrap_or_default();
            let licensing = {
                let open = state.open.lock().unwrap();
                if open.remote.is_some() {
                    return Ok(failure(BusinessError::new(
                        "not_allowed",
                        "Activate on the PC that holds the file",
                    )));
                }
                open.licensing.clone()
            };
            let Some(licensing) = licensing else {
                return Ok(failure(BusinessError::new(
                    "unexpected",
                    "The app's data folder is not available",
                )));
            };
            let activated = tauri::async_runtime::spawn_blocking(move || {
                licensing.activate(&key, chrono::Utc::now())
            })
            .await
            .unwrap_or_else(|e| Err(BusinessError::new("unexpected", e.to_string())));
            state.open.lock().unwrap().apply_licence();
            result(activated.map(|s| serde_json::to_value(s).expect("serializes")))
        }
        "saveFile" => {
            let saved = (|| {
                let name: String = arg(&args, 0)?;
                let filter: String = arg(&args, 1)?;
                let extensions: Vec<String> = arg(&args, 2)?;
                let bytes: Vec<u8> = arg(&args, 3)?;
                Ok(json!(crate::files::save(
                    &app,
                    &name,
                    &filter,
                    &extensions,
                    &bytes
                )?))
            })();
            result(saved)
        }
        "openFile" => {
            let opened = (|| {
                let filter: String = arg(&args, 0)?;
                let extensions: Vec<String> = arg(&args, 1)?;
                Ok(match crate::files::open(&app, &filter, &extensions)? {
                    None => Value::Null,
                    Some((name, bytes)) => json!({ "name": name, "bytes": bytes }),
                })
            })();
            result(opened)
        }
        "savePdf" => {
            let html: Result<String, _> = arg(&args, 0);
            let name: Result<String, _> = arg(&args, 1);
            let saved = match (html, name) {
                (Ok(html), Ok(name)) => crate::files::save_pdf(&app, &html, &name)
                    .await
                    .map(|p| json!(p)),
                (Err(e), _) | (_, Err(e)) => Err(e),
            };
            result(saved)
        }
        "printLabelsTo" => {
            let html: Result<String, _> = arg(&args, 0);
            let printer: Result<String, _> = arg(&args, 1);
            let width: Result<f64, _> = arg(&args, 2);
            let height: Result<f64, _> = arg(&args, 3);
            let printed = match (html, printer, width, height) {
                (Ok(html), Ok(printer), Ok(width), Ok(height)) => {
                    crate::files::print_labels(&app, &html, &printer, width, height)
                        .await
                        .map(|_| Value::Null)
                }
                (Err(e), ..) | (_, Err(e), ..) | (.., Err(e), _) | (.., Err(e)) => Err(e),
            };
            result(printed)
        }
        "printers" => json!(crate::printing::installed()),
        "printRaw" => {
            let sent = (|| {
                let printer: crate::printing::Printer = arg(&args, 0)?;
                let bytes: Vec<u8> = arg(&args, 1)?;
                crate::printing::send(&printer, &bytes)
                    .map_err(|e| BusinessError::new("printer_failed", e))?;
                Ok(Value::Null)
            })();
            result(sent)
        }
        "etaCertificates" => tauri::async_runtime::spawn_blocking(crate::eta::list_certificates)
            .await
            .unwrap_or_else(|_| json!([])),
        "saveEtaSettings" => {
            let saved = (|| {
                let open = state.open.lock().unwrap();
                let business =
                    eta_manager(&open).ok_or_else(|| manager_only("sets up e-invoicing"))?;
                let mut input = args.first().cloned().unwrap_or(Value::Null);
                seal_fields(&mut input, &["clientSecret"])?;
                let input = serde_json::from_value(input)
                    .map_err(|e| BusinessError::new("unexpected", e.to_string()))?;
                business.set_eta_settings(&input)?;
                Ok(Value::Null)
            })();
            result(saved)
        }
        "saveEtaReceiptSettings" => {
            let saved = (|| {
                let open = state.open.lock().unwrap();
                let business =
                    eta_manager(&open).ok_or_else(|| manager_only("sets up e-receipts"))?;
                let mut input = args.first().cloned().unwrap_or(Value::Null);
                seal_fields(&mut input, &["posClientSecret", "presharedKey"])?;
                let input = serde_json::from_value(input)
                    .map_err(|e| BusinessError::new("unexpected", e.to_string()))?;
                business.set_eta_receipt_settings(&input)?;
                Ok(Value::Null)
            })();
            result(saved)
        }
        "sendEtaNow" => {
            let file = {
                let open = state.open.lock().unwrap();
                eta_manager(&open)
                    .and(open.file.as_ref())
                    .map(Business::signed_out)
            };
            match file {
                None => failure(manager_only("sends e-invoices")),
                Some(file) => {
                    let sent =
                        tauri::async_runtime::spawn_blocking(move || crate::eta::cycle(&file))
                            .await;
                    match sent {
                        Ok(r) => result(r.map(|n| json!(n))),
                        Err(e) => failure(BusinessError::new("unexpected", e.to_string())),
                    }
                }
            }
        }
        "cancelEta" => {
            let cancelled = (|| {
                let kind: String = arg(&args, 0)?;
                let id: i64 = arg(&args, 1)?;
                let reason: String = arg(&args, 2)?;
                let file = {
                    let open = state.open.lock().unwrap();
                    eta_manager(&open)
                        .and(open.file.as_ref())
                        .map(Business::signed_out)
                };
                let Some(file) = file else {
                    return Err(BusinessError::new(
                        "eta_not_enabled",
                        "E-invoicing is off here",
                    ));
                };
                crate::eta::cancel(&file, &kind, id, &reason)?;
                Ok(Value::Null)
            })();
            result(cancelled)
        }
        "checkUpdate" => {
            // The screens' banner asks for the last answer only; the network is asked at start and on the Settings button.
            if args.first().and_then(Value::as_bool) == Some(true) {
                let last = state.last_update.lock().unwrap().clone();
                return Ok(ok(
                    serde_json::to_value(last.unwrap_or(UpdateCheck::None)).expect("serializes")
                ));
            }
            let checked = {
                let app = app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    app.state::<State>().update_check(&app)
                })
                .await
                .unwrap_or_else(|e| Err(BusinessError::new("unexpected", e.to_string())))
            };
            result(checked.map(|c| serde_json::to_value(c).expect("serializes")))
        }
        "installUpdate" => {
            let installed = {
                let app = app.clone();
                tauri::async_runtime::spawn_blocking(move || install_update(&app))
                    .await
                    .unwrap_or_else(|e| Err(BusinessError::new("unexpected", e.to_string())))
            };
            result(installed.map(|_| Value::Null))
        }
        other => not_ported(other),
    })
}

/**
 * Installs the newest eligible update: downloads it, checks it against the signed manifest,
 * backs up the business file this PC holds, then runs the installer and quits. A manager does it.
 */
fn install_update(app: &AppHandle) -> Result<(), BusinessError> {
    let state = app.state::<State>();
    let (remote, local_manager) = {
        let open = state.open.lock().unwrap();
        let manager = open
            .current()
            .and_then(Business::current_user)
            .is_some_and(|u| u.role == "manager");
        (open.remote.clone(), manager)
    };
    let manager = match &remote {
        Some(remote) => remote
            .call("currentUser", &[])
            .is_ok_and(|u| u["role"] == "manager"),
        None => local_manager,
    };
    if !manager {
        return Err(BusinessError::new(
            "not_allowed",
            "A manager installs updates",
        ));
    }
    if !cfg!(windows) {
        return Err(BusinessError::new(
            "unexpected",
            "Updates install on Windows",
        ));
    }
    let manifest = match state.update_check(app)? {
        UpdateCheck::None => return Ok(()),
        UpdateCheck::NotEligible { .. } => {
            return Err(BusinessError::new(
                "update_not_eligible",
                "Released after the support plan ended",
            ))
        }
        UpdateCheck::Available { manifest } => manifest,
    };
    let installer = crate::licence::download_installer(&manifest, &std::env::temp_dir())?;
    {
        let open = state.open.lock().unwrap();
        if let (Some(current), None) = (open.current(), &open.remote) {
            current.backup_before_update(&manifest.version)?;
        }
    }
    crate::licence::run_installer(&installer)?;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        app.exit(0);
    });
    Ok(())
}
