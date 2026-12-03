//! Horizon Offline: a terminal front end for the native Rust client.
//! No Java game and no fallback route.
mod incremental;
mod minecraft_settings;
mod modloader;
mod performance;
mod profiles;
mod resourcepack;
mod servers;
mod ui;
mod updater;
mod ux;
use chrono::{DateTime, Local};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs,
    io::{self, IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::{Duration, Instant},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const SETTINGS_FILE: &str = "horizon-rust.json";

type Rgb = (u8, u8, u8);
const VIOLET: Rgb = (196, 181, 253);
const DEEP: Rgb = (109, 40, 217);
const GREEN: Rgb = (74, 222, 128);
const RED: Rgb = (248, 113, 113);
const YELLOW: Rgb = (250, 204, 21);
const GRAY: Rgb = (148, 163, 184);
const WHITE: Rgb = (241, 245, 249);

// ---------------------------------------------------------------- options

#[derive(Clone)]
struct Options {
    plan: bool,
    check: bool,
    menu: bool,
    help: bool,
    version: bool,
    licenses: bool,
    no_update: bool,
    updates_check: bool,
    prepare: bool,
    profile: Option<String>,
    forwarded: Vec<OsString>,
}

fn parse(args: impl IntoIterator<Item = OsString>, interactive: bool) -> Result<Options, String> {
    let mut options = Options {
        plan: false,
        check: false,
        menu: false,
        help: false,
        version: false,
        licenses: false,
        no_update: false,
        updates_check: false,
        prepare: true,
        profile: None,
        forwarded: Vec::new(),
    };
    let mut explicit = false;
    let mut args_iter = args.into_iter().peekable();
    while let Some(arg) = args_iter.next() {
        match arg.to_str() {
            Some("--java" | "--fabric") => {
                return Err(
                    "Java fallback was removed. Only the native Rust client is supported.".into(),
                );
            }
            Some("--rust") => explicit = true,
            Some("--plan" | "-PlanOnly") => {
                options.plan = true;
                explicit = true;
            }
            Some("--check") => {
                options.check = true;
                explicit = true;
            }
            Some("--menu") => {
                options.menu = true;
                explicit = true;
            }
            Some("--no-prepare") => {
                options.prepare = false;
                explicit = true;
            }
            Some("--help" | "-h") => options.help = true,
            Some("--version" | "-V") => options.version = true,
            Some("--licenses") => options.licenses = true,
            Some("--no-update") => options.no_update = true,
            Some("--updates-check") => {
                options.updates_check = true;
                explicit = true;
            }
            Some("--profile") => {
                if let Some(next) = args_iter.next() {
                    options.profile = next.to_str().map(|s| s.to_string());
                    explicit = true;
                } else {
                    return Err("--profile requires a profile name".into());
                }
            }
            _ => {
                options.forwarded.push(arg);
                explicit = true;
            }
        }
    }
    if !explicit && interactive && !options.help {
        options.menu = true;
    }
    if options.menu && (options.plan || options.check || !options.forwarded.is_empty()) {
        return Err("use --menu alone, or --rust/--plan/--check with script options".into());
    }
    Ok(options)
}

// --------------------------------------------------------------- settings

/// The player's choices, kept in `horizon-rust.json` beside the launcher.
#[derive(Clone, Debug, PartialEq)]
struct Settings {
    name: String,
    minecraft_dir: Option<String>,
    /// Paths found by the last successful check; lets the game start without PowerShell.
    launch: Option<Launch>,
}

#[derive(Clone, Debug, PartialEq)]
struct Launch {
    client: String,
    resources: String,
    home: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name: "Player".into(),
            minecraft_dir: None,
            launch: None,
        }
    }
}

fn valid_name(name: &str) -> bool {
    (3..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Settings {
    fn load(root: &Path) -> Self {
        let mut settings = Self::default();
        let Ok(text) = fs::read_to_string(root.join(SETTINGS_FILE)) else {
            return settings;
        };
        let Ok(value) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else {
            return settings;
        };
        if let Some(name) = value["name"].as_str().filter(|n| valid_name(n)) {
            settings.name = name.into();
        }
        if let Some(dir) = value["minecraft_dir"].as_str().filter(|d| !d.is_empty()) {
            settings.minecraft_dir = Some(dir.into());
        }
        let launch = &value["launch"];
        if let (Some(client), Some(resources), Some(home)) = (
            launch["client"].as_str(),
            launch["resources"].as_str(),
            launch["home"].as_str(),
        ) {
            settings.launch = Some(Launch {
                client: client.into(),
                resources: resources.into(),
                home: home.into(),
            });
        }
        settings
    }

    fn save(&self, root: &Path) -> Result<(), String> {
        let launch = self
            .launch
            .as_ref()
            .map(|l| json!({ "client": l.client, "resources": l.resources, "home": l.home }));
        let value =
            json!({ "name": self.name, "minecraft_dir": self.minecraft_dir, "launch": launch });
        let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
        fs::write(root.join(SETTINGS_FILE), text)
            .map_err(|e| format!("не удалось сохранить {SETTINGS_FILE}: {e}"))
    }
}

fn has_flag(args: &[OsString], flag: &str) -> bool {
    args.iter()
        .any(|a| a.to_str().is_some_and(|a| a.eq_ignore_ascii_case(flag)))
}

/// Adds the saved nickname and Minecraft folder unless the command line set them.
fn apply_settings(options: &mut Options, settings: &Settings) {
    if !has_flag(&options.forwarded, "-Name") {
        options.forwarded.push("-Name".into());
        options.forwarded.push(settings.name.clone().into());
    }
    let dir = settings
        .minecraft_dir
        .as_ref()
        .filter(|_| !has_flag(&options.forwarded, "-MinecraftDir"));
    if let Some(dir) = dir {
        options.forwarded.push("-MinecraftDir".into());
        options.forwarded.push(dir.clone().into());
    }
}

// --------------------------------------------------------- native launch

/// The folder the launcher works from: the package with `scripts/`, else the folder holding the
/// original `horizon-launcher.exe` (the folder-of-exes mode, see [`Standalone`]).
fn root() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    root_for(&exe, standalone_forced())
}

fn root_for(exe: &Path, forced: bool) -> Result<PathBuf, String> {
    let parent = exe.parent().ok_or("cannot locate the executable folder")?;
    for candidate in [Some(parent), parent.parent()].into_iter().flatten() {
        if (!forced && candidate.join(SCRIPT).is_file()) || official_launcher(candidate).is_some() {
            return Ok(candidate.to_path_buf());
        }
    }
    Err(
        "положи оригинальный horizon-launcher.exe (из релиза Horizon) рядом с этим лаунчером"
            .into(),
    )
}

const SCRIPT: &str = "scripts/Start-HorizonFabric.ps1";
const RESOURCES_MANIFEST: &str = "horizon-resources.json";
const CLIENT_EXE: &str = "horizon-client.exe";

fn standalone_forced() -> bool {
    std::env::var_os("HORIZON_RUST_STANDALONE").is_some_and(|v| v == "1")
}

/// The folder-of-exes mode: no scripts and no source tree, just this launcher and the original
/// `horizon-launcher.exe`. Everything is kept in `Horizon Rust Data/` beside them. The original
/// launcher's own `install` downloads (and signature-checks) the client and its `prepare` builds
/// the resources from the player's Minecraft folder; the game then starts from here, offline.
struct Standalone {
    official: PathBuf,
    data: PathBuf,
}

fn standalone(root: &Path) -> Option<Standalone> {
    if !standalone_forced() && root.join(SCRIPT).is_file() {
        return None;
    }
    let legacy = root.join("Horizon Rust Data");
    let data = if legacy.is_dir() {
        legacy
    } else {
        root.join("Horizon Offline Data")
    };
    Some(Standalone {
        official: official_launcher(root)?,
        data,
    })
}

impl Standalone {
    fn home(&self) -> PathBuf {
        self.data.join("game")
    }

    /// The newest fully installed client folder: the program plus the `.installed` mark.
    fn installed(&self) -> Option<PathBuf> {
        fs::read_dir(self.data.join("versions"))
            .ok()?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.join(CLIENT_EXE).is_file())
            .filter_map(|p| {
                let stamp = fs::metadata(p.join(".installed")).ok()?.modified().ok()?;
                Some((stamp, p))
            })
            .max()
            .map(|(_, p)| p)
    }

    fn resources_of(dir: &Path) -> PathBuf {
        let version = fs::read_to_string(dir.join("research-lock.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["minecraft"]["version"].as_str().map(String::from))
            .unwrap_or_else(|| "26.3".into());
        dir.join(".local/horizon-client").join(version)
    }

    fn report(&self) -> Report {
        let dir = self.installed();
        let resources = dir.as_deref().map(Self::resources_of);
        let text = |p: Option<PathBuf>| {
            p.map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        Report {
            ready: true,
            client_exists: dir.is_some(),
            resources_prepared: resources
                .as_ref()
                .is_some_and(|r| r.join(RESOURCES_MANIFEST).is_file()),
            client: text(dir.map(|d| d.join(CLIENT_EXE))),
            resources: text(resources),
            home: self.home().to_string_lossy().into_owned(),
            problems: Vec::new(),
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.official);
        command
            .env("HORIZON_LAUNCHER_HOME", &self.data)
            .env("HORIZON_HOME", self.home())
            .env("HORIZON_LAUNCHER_NO_SELF_UPDATE", "1");
        command
    }

    fn run_official(&self, args: &[String]) -> Result<(), String> {
        fs::create_dir_all(&self.data).map_err(|e| e.to_string())?;
        let status = ui::run_command(self.command().args(args), "Подготовка ресурсов Minecraft")?;
        if status.success() {
            Ok(())
        } else {
            Err(format!(
                "horizon-launcher {} завершился с ошибкой ({status})",
                args.join(" ")
            ))
        }
    }

    fn install(&self) -> Result<InstallOutcome, String> {
        install_client(|| self.command())
    }

    fn prepare(&self, settings: &Settings) -> Result<(), String> {
        println!("\n  Ресурсы Minecraft 26.3 · первая подготовка может занять несколько минут.");
        let mut args = vec!["prepare".to_string()];
        if let Some(dir) = &settings.minecraft_dir {
            args.push("--minecraft".into());
            args.push(dir.clone());
        }
        self.run_official(&args)
    }

    /// Downloads and prepares whatever is missing, then says where the game is.
    fn ensure(&self, settings: &Settings) -> Result<Launch, String> {
        if self.installed().is_none() {
            self.install()?;
        }
        let dir = self
            .installed()
            .ok_or("клиент Horizon не установился: проверь интернет и повтори (пункт 6)")?;
        let resources = Self::resources_of(&dir);
        if !resources.join(RESOURCES_MANIFEST).is_file() {
            self.prepare(settings)?;
            if !resources.join(RESOURCES_MANIFEST).is_file() {
                return Err("ресурсы не подготовились. Нужна установленная Minecraft 26.3: укажи её папку (пункт 4)".into());
            }
        }
        Ok(Launch {
            client: dir.join(CLIENT_EXE).to_string_lossy().into_owned(),
            resources: resources.to_string_lossy().into_owned(),
            home: self.home().to_string_lossy().into_owned(),
        })
    }
}

fn command(root: &Path, options: &Options) -> Command {
    let mut command = Command::new("powershell.exe");
    command
        .env_remove("PSModulePath")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(root.join("scripts/Start-HorizonFabric.ps1"));
    if options.prepare && !options.forwarded.iter().any(|a| a == "-Prepare") {
        command.arg("-Prepare");
    }
    if options.plan || options.check {
        command.arg("-PlanOnly");
    }
    command.args(&options.forwarded);
    command
}

struct Report {
    ready: bool,
    client_exists: bool,
    resources_prepared: bool,
    client: String,
    resources: String,
    home: String,
    problems: Vec<String>,
}

fn preflight(root: &Path, options: &Options) -> Result<Report, String> {
    if let Some(folder_mode) = standalone(root) {
        return Ok(folder_mode.report());
    }
    let out = command(root, options)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let value: Value =
        serde_json::from_str(text.trim_start_matches('\u{feff}').trim()).map_err(|e| {
            format!(
                "native preflight: {e}\n{}",
                String::from_utf8_lossy(&out.stderr)
            )
        })?;
    let text_of = |key: &str| value[key].as_str().unwrap_or_default().to_string();
    Ok(Report {
        ready: value["ReadyForRequestedAction"].as_bool().unwrap_or(false),
        client_exists: value["ClientExists"].as_bool().unwrap_or(false),
        resources_prepared: value["ResourcesPrepared"].as_bool() == Some(true),
        client: text_of("ClientExecutable"),
        resources: text_of("Resources"),
        home: text_of("HorizonHome"),
        problems: value["Problems"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
    })
}

/// Keeps the paths of a fully ready install, or forgets them when it is not ready.
fn remember(settings: &mut Settings, root: &Path, report: &Report) {
    let complete = report.client_exists
        && report.resources_prepared
        && !report.client.is_empty()
        && !report.resources.is_empty()
        && !report.home.is_empty();
    let launch = complete.then(|| Launch {
        client: report.client.clone(),
        resources: report.resources.clone(),
        home: report.home.clone(),
    });
    if settings.launch != launch {
        settings.launch = launch;
        let _ = settings.save(root);
    }
}

/// The client started the way Start-HorizonFabric.ps1 starts it, minus PowerShell and its checks.
fn direct_command(settings: &Settings) -> Option<Command> {
    launch_command(settings.launch.as_ref()?, &settings.name)
}

fn launch_command(launch: &Launch, name: &str) -> Option<Command> {
    if !Path::new(&launch.client).is_file()
        || !Path::new(&launch.resources)
            .join(RESOURCES_MANIFEST)
            .is_file()
    {
        return None;
    }
    let mut command = Command::new(&launch.client);
    command
        .args(["--resources", &launch.resources, "--name", name])
        .env("HORIZON_HOME", &launch.home)
        .env_remove("HORIZON_SESSION_FILE");
    Some(command)
}

/// The original Horizon launcher, unmodified, kept beside this one or in `bin/`.
fn official_launcher(root: &Path) -> Option<PathBuf> {
    ["horizon-launcher.exe", "bin/horizon-launcher.exe"]
        .iter()
        .map(|p| root.join(p))
        .find(|p| p.is_file())
}

#[derive(Debug, PartialEq)]
enum InstallOutcome {
    AlreadyCurrent(String),
    Installed(String),
    Updated(String),
}

impl InstallOutcome {
    fn changed(&self) -> bool {
        !matches!(self, Self::AlreadyCurrent(_))
    }

    fn message(&self) -> String {
        match self {
            Self::AlreadyCurrent(tag) => {
                format!("Уже обновлено. Установлена последняя версия Horizon: {tag}.")
            }
            Self::Installed(tag) => format!("Клиент Horizon {tag} установлен."),
            Self::Updated(tag) => format!("Клиент Horizon обновлён до {tag}."),
        }
    }
}

#[derive(serde::Deserialize)]
struct AvailableRelease {
    tag: String,
    available_here: bool,
    installed: bool,
    prerelease: bool,
}

fn installed_tags(value: Value) -> Result<Vec<String>, String> {
    serde_json::from_value(value["installed"].clone())
        .map_err(|e| format!("не удалось прочитать список установленных версий: {e}"))
}

/// Use the official launcher's ordering and channel, exactly as `install latest` does, but
/// install the checked tag so a release published during the check cannot change the result.
fn update_client(
    mut query: impl FnMut(&[&str]) -> Result<Value, String>,
    install: impl FnOnce(&str, &[String]) -> Result<(), String>,
) -> Result<InstallOutcome, String> {
    let before = installed_tags(query(&["versions", "--installed", "--json"])?)?;
    let releases: Vec<AvailableRelease> =
        serde_json::from_value(query(&["versions", "--json"])?)
            .map_err(|e| format!("не удалось прочитать список обновлений: {e}"))?;
    let latest = releases
        .iter()
        .find(|r| r.available_here && !r.prerelease && !r.tag.is_empty())
        .ok_or("пока нет доступной версии Horizon для этой системы. Повтори проверку позже")?;
    if latest.installed && before.contains(&latest.tag) {
        return Ok(InstallOutcome::AlreadyCurrent(latest.tag.clone()));
    }
    install(&latest.tag, &before)?;
    let after = installed_tags(query(&["versions", "--installed", "--json"])?)?;
    if !after.contains(&latest.tag) {
        return Err(format!(
            "установка Horizon {} не подтверждена. Повтори попытку",
            latest.tag
        ));
    }
    if before.is_empty() {
        Ok(InstallOutcome::Installed(latest.tag.clone()))
    } else {
        Ok(InstallOutcome::Updated(latest.tag.clone()))
    }
}

/// Drain both pipes while waiting, including on timeout: a full release list must never block
/// the child on a pipe buffer. An unreachable server returns to the menu after 30 seconds.
fn official_json(command: &mut Command, timeout: Duration) -> Result<Value, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let result = pipe
                .ok_or_else(|| io::Error::other("нет канала вывода"))?
                .read_to_end(&mut bytes);
            result.map(|_| bytes)
        })
    };
    let stdout = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(25))
            }
            result => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(match result {
                    Err(e) => e.to_string(),
                    _ => "сервер не ответил за 30 секунд. Проверь интернет и повтори".into(),
                });
            }
        }
    };
    let read = |thread: std::thread::JoinHandle<io::Result<Vec<u8>>>| {
        thread
            .join()
            .map_err(|_| "не удалось прочитать ответ лаунчера".to_string())?
            .map_err(|e| e.to_string())
    };
    let out = read(stdout);
    let err = read(stderr);
    let status = status?;
    let out = out?;
    let err = err?;
    if !status.success() {
        return Err(format!(
            "horizon-launcher ({status}): {}",
            String::from_utf8_lossy(&err).trim()
        ));
    }
    serde_json::from_slice(&out).map_err(|e| format!("некорректный ответ horizon-launcher: {e}"))
}

/// Downloads only a missing version; signature checks remain in the original launcher.
fn install_client(make_command: impl Fn() -> Command) -> Result<InstallOutcome, String> {
    incremental::recover_pending(&make_command())?;
    let mut checking = Some(ui::Task::new("Клиент Horizon · проверка версии"));
    let result = update_client(
        |args| {
            official_json(make_command().args(args), Duration::from_secs(30))
                .map_err(|e| format!("Не удалось проверить версии Horizon: {e}"))
        },
        |tag, installed| {
            if let Some(task) = checking.take() {
                task.finish();
            }
            println!(
                "\n  Скачиваю Horizon {tag} (подпись проверяет официальный horizon-launcher)."
            );
            if let Some(summary) = incremental::install(&make_command, tag, installed)? {
                println!(
                    "  Файлы: без изменений — {}, заменено — {}, добавлено — {}, удалено устаревших — {}.",
                    summary.kept, summary.replaced, summary.added, summary.removed
                );
                if summary.resources_kept {
                    println!(
                        "  Готовые ресурсы Minecraft сохранены, повторная подготовка не нужна."
                    );
                }
            }
            Ok(())
        },
    );
    if let Some(task) = checking {
        if result.is_ok() {
            task.finish();
        }
    }
    result
}

fn install_runtime(root: &Path, profile_id: &str) -> Result<InstallOutcome, String> {
    if let Some(folder_mode) = standalone(root) {
        // Backup worlds before client update
        let home = folder_mode.home();
        let _ = profiles::backup_worlds(&home, profile_id);
        return folder_mode.install();
    }
    let exe = official_launcher(root)
        .ok_or("horizon-launcher.exe не найден: положи оригинальный лаунчер Horizon в эту папку")?;
    
    // Get home directory for backup
    let home = get_horizon_home(root)?;
    let _ = profiles::backup_worlds(&home, profile_id);
    
    install_client(|| {
        let mut command = Command::new(&exe);
        command.env("HORIZON_LAUNCHER_NO_SELF_UPDATE", "1");
        command
    })
}

/// Get Horizon home directory for world backup
fn get_horizon_home(root: &Path) -> Result<PathBuf, String> {
    // Check standalone data folder first
    let legacy = root.join("Horizon Rust Data");
    let data = if legacy.is_dir() {
        legacy
    } else {
        root.join("Horizon Offline Data")
    };
    let home = data.join("game");
    if home.exists() {
        return Ok(home);
    }
    // Fallback: check APPDATA
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let home = PathBuf::from(appdata).join("horizon-launcher").join("game");
        if home.exists() {
            return Ok(home);
        }
    }
    // Return default anyway (backup will just skip if no saves)
    Ok(data.join("game"))
}

/// One check of the files; downloads the client first when it is missing altogether.
fn check_and_install(root: &Path, settings: &Settings, profile_id: &str) -> Option<Report> {
    let first = check_options(settings)
        .and_then(|o| preflight(root, &o))
        .ok()?;
    if first.client_exists || official_launcher(root).is_none() {
        return Some(first);
    }
    match install_runtime(root, profile_id) {
        Ok(_) => check_options(settings)
            .and_then(|o| preflight(root, &o))
            .ok()
            .or(Some(first)),
        Err(e) => {
            eprintln!("  {e}");
            Some(first)
        }
    }
}

/// Starts the game. With remembered paths there is no PowerShell and no checking; the first
/// start (or after the folder changed) checks once, and preparation still goes through the script.
fn start_game(
    root: &Path,
    settings: &mut Settings,
    options: &Options,
    custom_args: bool,
    profile_id: &str,
    perf_config: &performance::PerformanceConfig,
) -> Result<bool, String> {
    if let Some(folder_mode) = standalone(root) {
        let launch = folder_mode.ensure(settings)?;
        fs::create_dir_all(&launch.home).map_err(|e| e.to_string())?;
        import_options(root, settings, Path::new(&launch.home), false);
        let mut command =
            launch_command(&launch, &settings.name).ok_or("файлы клиента не найдены")?;
        println!("\n  Запускаю клиент…");
        return command
            .current_dir(&launch.home)
            .status()
            .map(|s| s.success())
            .map_err(|e| e.to_string());
    }
    if !custom_args {
        let report = direct_command(settings)
            .is_none()
            .then(|| check_and_install(root, settings, profile_id))
            .flatten();
        if let Some(report) = report {
            if report.ready && !report.home.is_empty() {
                import_options(root, settings, Path::new(&report.home), false);
            }
            remember(settings, root, &report);
        }
        if let Some(mut command) = direct_command(settings) {
            if let Some(launch) = &settings.launch {
                fs::create_dir_all(&launch.home).map_err(|e| e.to_string())?;
                import_options(root, settings, Path::new(&launch.home), false);
                command.current_dir(&launch.home);
            }
            return command
                .status()
                .map(|s| s.success())
                .map_err(|e| e.to_string());
        }
    }
    
    // Apply performance config JVM args for script mode (Java launcher)
    let mut options = options.clone();
    let jvm_args = perf_config.get_jvm_args();
    if !jvm_args.is_empty() {
        // Pass JVM args through environment variable or script args
        // The PowerShell script can read JVM_ARGS env var
        for arg in jvm_args {
            options.forwarded.push(arg.into());
        }
    }
    
    // Set Java path if overridden
    if let Some(java_path) = &perf_config.java_path_override {
        options.forwarded.push("-JavaPath".into());
        options.forwarded.push(java_path.to_string_lossy().into_owned().into());
    }
    
    command(root, &options)
        .status()
        .map(|s| s.success())
        .map_err(|e| e.to_string())
}

fn check_options(settings: &Settings) -> Result<Options, String> {
    let mut options = parse(["--check".into()], false)?;
    apply_settings(&mut options, settings);
    Ok(options)
}

fn import_options(root: &Path, settings: &Settings, home: &Path, manual: bool) {
    match minecraft_settings::import(root, settings.minecraft_dir.as_deref(), home, manual) {
        Ok(minecraft_settings::Imported::Copied { source, backup }) => {
            println!(
                "\n  Настройки Minecraft импортированы: {}",
                source.display()
            );
            if let Some(backup) = backup {
                println!("  Предыдущие настройки сохранены: {}", backup.display());
            }
        }
        Ok(minecraft_settings::Imported::NotFound) if manual => {
            println!("\n  options.txt не найден. Укажи папку Minecraft (пункт 4) и повтори.")
        }
        Ok(_) if manual => println!("\n  Настройки уже совпадают с Minecraft."),
        Err(e) => eprintln!("\n  {e}"),
        _ => {}
    }
}

// ------------------------------------------------------------------- look

struct Style {
    color: bool,
}

fn short_path(text: &str, width: usize) -> String {
    let chars: Vec<_> = text.chars().collect();
    if chars.len() <= width {
        return text.into();
    }
    format!(
        "{}…{}",
        chars[..12].iter().collect::<String>(),
        chars[chars.len() - (width - 13)..]
            .iter()
            .collect::<String>()
    )
}

fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

impl Style {
    fn fg(&self, c: Rgb, text: &str) -> String {
        if self.color {
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", c.0, c.1, c.2)
        } else {
            text.to_string()
        }
    }
    fn bold(&self, c: Rgb, text: &str) -> String {
        if self.color {
            format!("\x1b[1;38;2;{};{};{}m{text}\x1b[0m", c.0, c.1, c.2)
        } else {
            text.to_string()
        }
    }
}

// Five-pixel glyphs packed into half-blocks: a Minecraft-style wordmark using the terminal's
// own font, with square pixels and no system font installation.
fn pixel_glyph(letter: char) -> [&'static str; 5] {
    match letter {
        'H' => ["10001", "10001", "11111", "10001", "10001"],
        'O' => ["01110", "10001", "10001", "10001", "01110"],
        'R' => ["11110", "10001", "11110", "10100", "10010"],
        'I' => ["11111", "00100", "00100", "00100", "11111"],
        'Z' => ["11111", "00010", "00100", "01000", "11111"],
        'N' => ["10001", "11001", "10101", "10011", "10001"],
        'F' => ["11111", "10000", "11110", "10000", "10000"],
        'L' => ["10000", "10000", "10000", "10000", "11111"],
        'E' => ["11111", "10000", "11110", "10000", "11111"],
        _ => ["00000"; 5],
    }
}

fn logo_rows() -> Vec<String> {
    let mut rows = Vec::new();
    for word in ["HORIZON", "OFFLINE"] {
        for row in (0..5).step_by(2) {
            let letters: Vec<String> = word
                .chars()
                .map(|c| {
                    let glyph = pixel_glyph(c);
                    (0..5)
                        .map(|column| {
                            match (
                                glyph[row].as_bytes()[column] == b'1',
                                row + 1 < 5 && glyph[row + 1].as_bytes()[column] == b'1',
                            ) {
                                (true, true) => '█',
                                (true, false) => '▀',
                                (false, true) => '▄',
                                _ => ' ',
                            }
                        })
                        .collect()
                })
                .collect();
            rows.push(letters.join(" "));
        }
    }
    rows
}

fn banner(st: &Style) -> String {
    let mut out = String::new();
    for (i, row) in logo_rows().iter().enumerate() {
        out += &format!("  {}\n", st.fg(lerp(VIOLET, DEEP, i as f32 / 7.0), row));
    }
    out += &format!(
        "\n  {}  {}\n  {} {}\n  {}\n",
        st.bold(WHITE, "HORIZON OFFLINE"),
        st.fg(GRAY, &format!("v{VERSION} · Minecraft 26.3")),
        st.fg(WHITE, "by"),
        st.bold(VIOLET, "RRM Network"),
        st.fg(DEEP, &"─".repeat(51)),
    );
    out
}

enum Probe<'a> {
    Skipped,
    Failed(&'a str),
    Done(&'a Report),
}

fn dot(st: &Style, c: Rgb) -> String {
    st.fg(c, "●")
}

fn status_panel(st: &Style, settings: &Settings, probe: &Probe) -> String {
    let label = |t: &str| st.fg(GRAY, &format!("{t:<10}"));
    let mut out = String::new();
    out += &format!("  {} {}\n", label("Игрок"), st.bold(WHITE, &settings.name));
    out += &format!(
        "  {} {}\n",
        label("Minecraft"),
        short_path(
            settings
                .minecraft_dir
                .as_deref()
                .unwrap_or("автопоиск · .minecraft / TLauncher"),
            58
        )
    );
    match probe {
        Probe::Skipped => {
            let text = if direct_command(settings).is_some() {
                "готов к запуску · проверка файлов: 3"
            } else {
                "проверить файлы: 3 · или нажми Играть"
            };
            out += &format!("  {} {}\n", label("Статус"), st.fg(GRAY, text));
        }
        Probe::Failed(e) => {
            out += &format!(
                "  {} {} {}\n",
                label("Статус"),
                dot(st, RED),
                st.fg(RED, e.lines().next().unwrap_or("ошибка"))
            );
        }
        Probe::Done(r) => {
            let client = if r.client_exists {
                format!("{} найден", dot(st, GREEN))
            } else if r.ready {
                format!("{} установится при запуске", dot(st, YELLOW))
            } else {
                format!("{} не найден", dot(st, RED))
            };
            let resources = if r.resources_prepared {
                format!("{} готовы", dot(st, GREEN))
            } else if r.ready {
                format!("{} подготовятся при запуске", dot(st, YELLOW))
            } else {
                format!("{} не готовы", dot(st, RED))
            };
            out += &format!(
                "  {} {client}\n  {} {resources}\n",
                label("Клиент"),
                label("Ресурсы")
            );
            if !r.home.is_empty() {
                out += &format!(
                    "  {} {}\n",
                    label("Данные"),
                    st.fg(GRAY, &short_path(&r.home, 58))
                );
            }
            for problem in &r.problems {
                out += &format!("  {} {}\n", st.fg(RED, "!"), st.fg(RED, problem));
            }
        }
    }
    out
}

fn menu_text(st: &Style, settings: &Settings, profiles: &profiles::Profiles) -> String {
    let key = |k: &str| st.bold(VIOLET, &format!("[{k}]"));
    let current = profiles.get_current().map(|p| p.name.as_str()).unwrap_or("?");
    format!(
        "  {} {}  {}\n\n  {} Ник игрока            {} Папка Minecraft\n  {} Проверить файлы       {} Папка игры\n  {} Установить / обновить Horizon\n  {} Импортировать настройки Minecraft\n  {} Обновления программы и лаунчера\n  {} Профили\n  {} Серверы\n\n  {} Выход                {}\n",
        key("1"),
        st.bold(WHITE, "► ИГРАТЬ"),
        st.fg(GRAY, &format!("как {}", settings.name)),
        key("2"),
        key("4"),
        key("3"),
        key("5"),
        key("6"),
        key("7"),
        key("8"),
        key("9"),
        key("s"),
        key("0"),
        st.fg(GRAY, &format!("Enter — играть  |  Профиль: {}", current)),
    )
}

#[cfg(windows)]
fn console_output() -> Option<fs::File> {
    use std::ffi::c_void;
    use std::os::windows::io::FromRawHandle;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(id: u32) -> *mut c_void;
        fn GetFileType(handle: *mut c_void) -> u32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            sharing: u32,
            security: *mut c_void,
            creation: u32,
            flags: u32,
            template: *mut c_void,
        ) -> *mut c_void;
    }
    // A console may have a write-only stdout handle, which Rust's IsTerminal rejects. Open a
    // read/write handle to that same console for mode queries and clearing. Pipes/files stay plain.
    // SAFETY: all pointers are valid for the duration of these Win32 calls; File owns the new handle.
    unsafe {
        if GetFileType(GetStdHandle(-11i32 as u32)) != 2 {
            return None;
        }
        let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
        let handle = CreateFileW(
            name.as_ptr(),
            0xC0000000,
            3,
            std::ptr::null_mut(),
            3,
            0,
            std::ptr::null_mut(),
        );
        if handle.is_null() || handle as isize == -1 {
            return None;
        }
        Some(fs::File::from_raw_handle(handle))
    }
}

fn terminal_output() -> bool {
    #[cfg(windows)]
    {
        console_output().is_some()
    }
    #[cfg(not(windows))]
    {
        io::stdout().is_terminal()
    }
}

/// Redraw the console independently of whether coloured text was requested.
/// Redirected output stays a plain transcript, while an interactive terminal keeps one screen.
fn clear() {
    if !terminal_output() {
        return;
    }
    if enable_vt() {
        print!("\x1b[H\x1b[2J\x1b[3J\x1b]0;HORIZON OFFLINE — RRM Network\x07");
        let _ = io::stdout().flush();
    } else {
        clear_console_buffer();
    }
}

#[cfg(windows)]
fn clear_console_buffer() {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Coord {
        x: i16,
        y: i16,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }
    #[repr(C)]
    #[derive(Default)]
    struct BufferInfo {
        size: Coord,
        cursor: Coord,
        attributes: u16,
        window: Rect,
        max_size: Coord,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleScreenBufferInfo(handle: *mut c_void, info: *mut BufferInfo) -> i32;
        fn FillConsoleOutputCharacterW(
            handle: *mut c_void,
            character: u16,
            count: u32,
            start: Coord,
            written: *mut u32,
        ) -> i32;
        fn FillConsoleOutputAttribute(
            handle: *mut c_void,
            attributes: u16,
            count: u32,
            start: Coord,
            written: *mut u32,
        ) -> i32;
        fn SetConsoleCursorPosition(handle: *mut c_void, position: Coord) -> i32;
    }
    // SAFETY: the handle comes from Windows; every pointer refers to a valid local structure.
    // GetConsoleScreenBufferInfo also ensures a redirected file/pipe cannot be cleared.
    let Some(console) = console_output() else {
        return;
    };
    unsafe {
        let handle = console.as_raw_handle();
        let mut info = BufferInfo::default();
        if GetConsoleScreenBufferInfo(handle, &mut info) == 0
            || info.size.x <= 0
            || info.size.y <= 0
        {
            return;
        }
        let cells = info.size.x as u32 * info.size.y as u32;
        let mut written = 0;
        let origin = Coord::default();
        FillConsoleOutputCharacterW(handle, b' ' as u16, cells, origin, &mut written);
        FillConsoleOutputAttribute(handle, info.attributes, cells, origin, &mut written);
        SetConsoleCursorPosition(handle, origin);
    }
}

#[cfg(not(windows))]
fn clear_console_buffer() {}

#[cfg(windows)]
fn enable_vt() -> bool {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleMode(handle: *mut c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: *mut c_void, mode: u32) -> i32;
    }
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    // SAFETY: plain Win32 console calls with a handle the system returned.
    let Some(console) = console_output() else {
        return false;
    };
    unsafe {
        let handle = console.as_raw_handle();
        let mut mode = 0u32;
        if handle.is_null() || handle as isize == -1 || GetConsoleMode(handle, &mut mode) == 0 {
            return false;
        }
        SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

#[cfg(not(windows))]
fn enable_vt() -> bool {
    true
}

// ------------------------------------------------------------------- menu

fn prompt(text: &str) -> Option<String> {
    print!("{text}");
    io::stdout().flush().ok()?;
    let mut line = String::new();
    if io::stdin().read_line(&mut line).ok()? == 0 {
        return None;
    }
    Some(line.trim().to_string())
}

/// `false` when input ended (pipe closed).
fn pause() -> bool {
    prompt("\n  Enter — назад в меню...").is_some()
}

fn open_folder(path: &Path) -> Result<(), String> {
    if !path.is_dir() {
        return Err(format!(
            "папки ещё нет: {} (появится после первого запуска)",
            path.display()
        ));
    }
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(program)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn menu(root: &Path, st: &Style, mut updates: Vec<String>, profiles: &mut profiles::Profiles, perf_config: &performance::PerformanceConfig) -> Result<bool, String> {
    let mut probe: Option<Result<Report, String>> = None;
    let cheap = standalone(root).is_some();
    let mut checked = true;
    loop {
        let mut settings = Settings::load(root);
        if !checked || (cheap && probe.is_none()) {
            checked = true;
            if !cheap {
                println!("\n  {}", st.fg(GRAY, "Проверяю файлы…"));
            }
            probe = Some(check_options(&settings).and_then(|o| preflight(root, &o)));
            if let (false, Some(Ok(report))) = (cheap, &probe) {
                remember(&mut settings, root, report);
            }
        }
        clear();
        print!("\n{}", banner(st));
        let shown = match &probe {
            None => Probe::Skipped,
            Some(Err(e)) => Probe::Failed(e),
            Some(Ok(r)) => Probe::Done(r),
        };
        print!("{}", status_panel(st, &settings, &shown));
        for line in &updates {
            println!("  {}", st.fg(GRAY, line));
        }
        println!();
        print!("{}", menu_text(st, &settings, profiles));
        let Some(choice) = prompt("\n  Выбери [1]: ") else {
            return Ok(true);
        };
        match choice.as_str() {
            "" | "1" => {
                println!(
                    "\n  {} Запускаю Horizon Offline как {}…\n",
                    st.fg(VIOLET, "►"),
                    settings.name
                );
                let mut options = parse(["--rust".into()], false)?;
                apply_settings(&mut options, &settings);
                let current_profile = profiles.get_current().map(|p| p.id.as_str()).unwrap_or("default");
                match start_game(root, &mut settings, &options, false, current_profile, perf_config) {
                    Ok(true) => println!("\n  {}", st.fg(GREEN, "Игра завершена.")),
                    Ok(false) => println!("\n  {}", st.fg(RED, "Запуск завершился с ошибкой.")),
                    Err(e) => println!("\n  {}", st.fg(RED, &e)),
                }
                probe = None;
                if !pause() {
                    return Ok(true);
                }
            }
            "2" => {
                let Some(name) = prompt("\n  Новый ник (3–16: латиница, цифры, _): ")
                else {
                    return Ok(true);
                };
                if name.is_empty() {
                    continue;
                }
                if valid_name(&name) {
                    settings.name = name.clone();
                    // Also update profile
                    if let Some(p) = profiles.get_current_mut() {
                        p.name = name;
                        let _ = profiles.save(root);
                    }
                    if let Err(e) = settings.save(root) {
                        println!("  {}", st.fg(RED, &e));
                        if !pause() {
                            return Ok(true);
                        }
                    }
                } else {
                    println!(
                        "  {}",
                        st.fg(RED, "Ник: 3–16 символов, только латиница, цифры и _.")
                    );
                    if !pause() {
                        return Ok(true);
                    }
                }
            }
            "3" => checked = false,
            "4" => {
                println!(
                    "\n  {}",
                    st.fg(
                        GRAY,
                        "Папка, где лежит versions/26.3 (например .minecraft или папка TLauncher)."
                    )
                );
                let Some(dir) = prompt("  Путь (пусто — авто): ") else {
                    return Ok(true);
                };
                let dir = dir.trim_matches('"').to_string();
                if !dir.is_empty() && !Path::new(&dir).is_dir() {
                    println!("  {}", st.fg(RED, "Такой папки нет."));
                    if !pause() {
                        return Ok(true);
                    }
                    continue;
                }
                settings.minecraft_dir = (!dir.is_empty()).then_some(dir.clone());
                // Also update profile
                if let Some(p) = profiles.get_current_mut() {
                    p.minecraft_dir = (!dir.is_empty()).then_some(dir);
                    let _ = profiles.save(root);
                }
                settings.launch = None;
                if let Err(e) = settings.save(root) {
                    println!("  {}", st.fg(RED, &e));
                    if !pause() {
                        return Ok(true);
                    }
                }
                probe = None;
            }
            "5" => {
                let home = match &probe {
                    Some(Ok(r)) if !r.home.is_empty() => Ok(PathBuf::from(&r.home)),
                    _ => Err("сначала дай проверить файлы (пункт 3)".to_string()),
                };
                if let Err(e) = home.and_then(|h| open_folder(&h)) {
                    println!("  {}", st.fg(YELLOW, &e));
                    if !pause() {
                        return Ok(true);
                    }
                }
            }
            "6" => {
                let current_profile = profiles.get_current().map(|p| p.id.as_str()).unwrap_or("default");
                match install_runtime(root, current_profile) {
                    Ok(outcome) => {
                        if outcome.changed() {
                            settings.launch = None;
                            if let Err(e) = settings.save(root) {
                                println!("  {}", st.fg(RED, &e));
                            }
                            probe = None;
                            checked = false;
                        }
                        println!("\n  {}", st.fg(GREEN, &outcome.message()));
                    }
                    Err(e) => println!("\n  {}", st.fg(RED, &e)),
                }
                if !pause() {
                    return Ok(true);
                }
            }
            "7" => {
                let home = match &probe {
                    Some(Ok(report)) if !report.home.is_empty() => Ok(PathBuf::from(&report.home)),
                    _ if settings.launch.is_some() => {
                        Ok(PathBuf::from(&settings.launch.as_ref().unwrap().home))
                    }
                    _ => check_options(&settings)
                        .and_then(|o| preflight(root, &o))
                        .and_then(|r| {
                            if r.home.is_empty() {
                                Err("не найдена папка игры: сначала проверь файлы (пункт 3)".into())
                            } else {
                                Ok(PathBuf::from(r.home))
                            }
                        }),
                };
                match home {
                    Ok(home) => import_options(root, &settings, &home, true),
                    Err(e) => println!("\n  {}", st.fg(RED, &e)),
                }
                if !pause() {
                    return Ok(true);
                }
            }
            "8" => {
                let result = updater::run(root, true);
                if result.restarted {
                    return Ok(true);
                }
                updates = result.messages;
            }
            "9" => {
                // Profile management
                profile_menu(root, st, profiles, perf_config)?;
            }
            "s" | "S" => {
                // Server browser
                server_menu(root, st)?;
            }
            "0" | "q" | "Q" => return Ok(true),
            _ => {
                println!(
                    "  {}",
                    st.fg(YELLOW, "Введи номер 1–9, s, или 0. Enter — играть.")
                );
                if !pause() {
                    return Ok(true);
                }
            }
        }
    }
}

/// Sub-menu for profile management
fn profile_menu(root: &Path, st: &Style, profiles: &mut profiles::Profiles, perf_config: &performance::PerformanceConfig) -> Result<(), String> {
    loop {
        clear();
        print!("\n{}", banner(st));
        println!("  {}", st.bold(WHITE, "УПРАВЛЕНИЕ ПРОФИЛЯМИ"));
        println!("  {}", st.fg(DEEP, &"─".repeat(51)));
        println!();

        let current = profiles.get_current();
        for (i, p) in profiles.list().iter().enumerate() {
            let marker = if current.is_some_and(|c| c.id == p.id) {
                st.fg(VIOLET, "►")
            } else {
                st.fg(GRAY, " ")
            };
            let mc = p.minecraft_dir.as_deref().unwrap_or("авто");
            println!(
                "  {} {}) {} {}",
                marker,
                i + 1,
                st.bold(WHITE, &p.name),
                st.fg(GRAY, &format!("({})", p.id))
            );
            println!("      Minecraft: {}", st.fg(GRAY, mc));
        }
        println!();
        println!("  {} {}  {}", st.bold(VIOLET, "[A]"), st.bold(WHITE, "Создать профиль"), st.fg(GRAY, "добавить новый"));
        println!("  {} {}  {}", st.bold(VIOLET, "[R]"), st.bold(WHITE, "Переименовать"), st.fg(GRAY, "текущий профиль"));
        println!("  {} {}  {}", st.bold(VIOLET, "[D]"), st.bold(WHITE, "Удалить профиль"), st.fg(GRAY, "текущий профиль"));
        println!("  {} {}  {}", st.bold(VIOLET, "[S]"), st.bold(WHITE, "Переключить"), st.fg(GRAY, "выбрать другой"));
        println!("  {} {}  {}", st.bold(VIOLET, "[W]"), st.bold(WHITE, "Мир / Бэкапы"), st.fg(GRAY, "просмотр, восстановление"));
        println!("  {} {}  {}", st.bold(VIOLET, "[M]"), st.bold(WHITE, "Мод-лоадеры"), st.fg(GRAY, "Fabric, Forge, Quilt..."));
        println!("  {} {}  {}", st.bold(VIOLET, "[P]"), st.bold(WHITE, "Ресурс-пак / Шейдеры"), st.fg(GRAY, "управление паками"));
        println!("  {} {}  {}", st.bold(VIOLET, "[F]"), st.bold(WHITE, "Производительность"), st.fg(GRAY, "JVM args, RAM, GC, оптимизация"));
        println!("  {} {}  {}", st.bold(VIOLET, "[U]"), st.bold(WHITE, "Интерфейс / UX"), st.fg(GRAY, "Язык, тема, анимации, плагины"));
        println!("  {} {}  {}", st.bold(VIOLET, "[B]"), st.bold(WHITE, "Назад"), st.fg(GRAY, "в главное меню"));
        println!();

        let Some(choice) = prompt("\n  Выбери [B]: ") else { return Ok(()); };
        match choice.to_uppercase().as_str() {
            "A" => {
                let Some(id) = prompt("\n  ID профиля (латиница, цифры, -, _): ") else { continue };
                if id.is_empty() || !profiles::Profile::validate_id(&id) {
                    println!("  {}", st.fg(RED, "Неверный ID: только латиница, цифры, -, _ (макс. 32)"));
                    let _ = pause();
                    continue;
                }
                if profiles.list().iter().any(|p| p.id == id) {
                    println!("  {}", st.fg(RED, "Профиль с таким ID уже существует"));
                    let _ = pause();
                    continue;
                }
                let Some(name) = prompt("  Имя профиля: ") else { continue };
                if name.is_empty() || !profiles::Profile::validate_name(&name) {
                    println!("  {}", st.fg(RED, "Неверное имя: 1-32 символа"));
                    let _ = pause();
                    continue;
                }
                let new_profile = profiles::Profile::new(id, name);
                profiles.add(new_profile)?;
                profiles.set_current(&id)?;
                profiles.save(root)?;
                println!("  {}", st.fg(GREEN, "Профиль создан и выбран"));
                let _ = pause();
            }
            "R" => {
                let current = profiles.get_current().cloned();
                if let Some(mut p) = current {
                    let Some(name) = prompt(&format!("\n  Новое имя (текущее: {}): ", p.name)) else { continue };
                    if name.is_empty() || !profiles::Profile::validate_name(&name) {
                        println!("  {}", st.fg(RED, "Неверное имя: 1-32 символа"));
                        let _ = pause();
                        continue;
                    }
                    p.name = name;
                    // Update in list
                    if let Some(idx) = profiles.profiles.iter().position(|x| x.id == p.id) {
                        profiles.profiles[idx] = p.clone();
                        profiles.save(root)?;
                        println!("  {}", st.fg(GREEN, "Профиль переименован"));
                    }
                }
                let _ = pause();
            }
            "D" => {
                if profiles.list().len() <= 1 {
                    println!("  {}", st.fg(RED, "Нельзя удалить единственный профиль"));
                    let _ = pause();
                    continue;
                }
                let current = profiles.get_current().cloned();
                if let Some(p) = current {
                    let confirm = prompt(&format!("\n  Удалить профиль '{}'? (y/N): ", p.name));
                    if confirm.as_deref().map(|c| c.to_lowercase() == "y").unwrap_or(false) {
                        let id = p.id.clone();
                        profiles.remove(&id)?;
                        profiles.save(root)?;
                        println!("  {}", st.fg(GREEN, "Профиль удален"));
                    }
                }
                let _ = pause();
            }
            "S" => {
                if profiles.list().len() <= 1 {
                    println!("  {}", st.fg(YELLOW, "Только один профиль"));
                    let _ = pause();
                    continue;
                }
                println!("\n  Доступные профили:");
                for (i, p) in profiles.list().iter().enumerate() {
                    println!("  {}) {} ({})", i + 1, p.name, p.id);
                }
                let Some(input) = prompt("\n  Номер профиля: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= profiles.list().len() {
                        let id = profiles.list()[idx - 1].id.clone();
                        profiles.set_current(&id)?;
                        profiles.update_last_used(&id);
                        profiles.save(root)?;
                        println!("  {}", st.fg(GREEN, "Профиль переключен"));
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "W" => {
                backup_menu(root, st, profiles)?;
            }
            "M" => {
                modloader_menu(root, st, profiles)?;
            }
            "P" => {
                resourcepack_menu(root, st, profiles)?;
            }
            "F" => {
                performance_menu(root, st, profiles, perf_config)?;
            }
            "U" => {
                ux_menu(root, st, profiles, perf_config)?;
            }
            "B" | "" => return Ok(()),
            _ => {
                println!("  {}", st.fg(YELLOW, "Введите A, R, D, S, W, M, P, F, U или B"));
                let _ = pause();
            }
        }
    }
}

/// Sub-menu for world backup management
fn backup_menu(root: &Path, st: &Style, profiles: &mut profiles::Profiles) -> Result<(), String> {
    let current = profiles.get_current().cloned();
    let profile_id = current.as_ref().map(|p| p.id.as_str()).unwrap_or("default");
    let home = get_horizon_home(root)?;

    loop {
        clear();
        print!("\n{}", banner(st));
        println!("  {}", st.bold(WHITE, "УПРАВЛЕНИЕ МИРОМ / БЭКАПАМИ"));
        println!("  {}", st.fg(DEEP, &"─".repeat(51)));
        println!();

        let backups = profiles::list_backups(&home);
        if backups.is_empty() {
            println!("  {}", st.fg(GRAY, "Бэкапов нет. Они создаются автоматически перед обновлением клиента."));
        } else {
            println!("  Доступные бэкапы (новые сверху):");
            for (i, backup) in backups.iter().enumerate() {
                let name = backup.file_name().unwrap().to_string_lossy();
                let meta = fs::metadata(backup).ok();
                let size = meta.map(|m| format!("{:.1} MB", m.len() as f64 / 1_048_576.0)).unwrap_or("?".into());
                let modified = meta.and_then(|m| m.modified().ok())
                    .map(|t| {
                        let secs = t.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
                        let dt = DateTime::<Local>::from(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs));
                        dt.format("%d.%m.%Y %H:%M").to_string()
                    }).unwrap_or("?".into());
                println!("  {}) {}  [{}]  {}", i + 1, st.bold(WHITE, name), st.fg(GRAY, size), st.fg(GRAY, modified));
            }
        }
        println!();
        println!("  {} {}  {}", st.bold(VIOLET, "[C]"), st.bold(WHITE, "Создать бэкап сейчас"), st.fg(GRAY, "ручное копирование мира"));
        println!("  {} {}  {}", st.bold(VIOLET, "[R]"), st.bold(WHITE, "Восстановить из бэкапа"), st.fg(GRAY, "выбрать номер из списка"));
        println!("  {} {}  {}", st.bold(VIOLET, "[D]"), st.bold(WHITE, "Удалить бэкап"), st.fg(GRAY, "выбрать номер из списка"));
        println!("  {} {}  {}", st.bold(VIOLET, "[B]"), st.bold(WHITE, "Назад"), st.fg(GRAY, "к профилям"));
        println!();

        let Some(choice) = prompt("\n  Выбери [B]: ") else { return Ok(()); };
        match choice.to_uppercase().as_str() {
            "C" => {
                println!("\n  {}", st.fg(GRAY, "Создание бэкапа..."));
                match profiles::backup_worlds(&home, profile_id) {
                    Ok(path) => println!("  {}", st.fg(GREEN, &format!("Бэкап создан: {}", path.display()))),
                    Err(e) => println!("  {}", st.fg(RED, &format!("Ошибка: {}", e))),
                }
                let _ = pause();
            }
            "R" => {
                if backups.is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет доступных бэкапов"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер бэкапа для восстановления: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= backups.len() {
                        let confirm = prompt(&format!("  Восстановить мир из бэкапа? Это перезапишет текущий мир! (y/N): "));
                        if confirm.as_deref().map(|c| c.to_lowercase() == "y").unwrap_or(false) {
                            println!("\n  {}", st.fg(GRAY, "Восстановление..."));
                            match profiles::restore_world(&home, &backups[idx - 1]) {
                                Ok(()) => println!("  {}", st.fg(GREEN, "Мир восстановлен успешно")),
                                Err(e) => println!("  {}", st.fg(RED, &format!("Ошибка: {}", e))),
                            }
                        }
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "D" => {
                if backups.is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет доступных бэкапов"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер бэкапа для удаления: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= backups.len() {
                        let confirm = prompt(&format!("  Удалить бэкап {}? (y/N): ", backups[idx - 1].file_name().unwrap().to_string_lossy()));
                        if confirm.as_deref().map(|c| c.to_lowercase() == "y").unwrap_or(false) {
                            if let Err(e) = fs::remove_file(&backups[idx - 1]) {
                                println!("  {}", st.fg(RED, &format!("Ошибка: {}", e)));
                            } else {
                                println!("  {}", st.fg(GREEN, "Бэкап удален"));
                            }
                        }
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "B" | "" => return Ok(()),
            _ => {
                println!("  {}", st.fg(YELLOW, "Введите C, R, D или B"));
                let _ = pause();
            }
        }
    }
}

/// Sub-menu for mod loader detection
fn modloader_menu(root: &Path, st: &Style, profiles: &mut profiles::Profiles) -> Result<(), String> {
    let current = profiles.get_current().cloned();
    let profile = current.as_ref().ok_or("No current profile")?;
    let mut instances = modloader::get_profile_mod_loaders(profile);

    loop {
        clear();
        print!("\n{}", banner(st));
        println!("  {}", st.bold(WHITE, "МОД-ЛОАДЕРЫ"));
        println!("  {}", st.fg(DEEP, &"─".repeat(51)));
        println!();

        if let Some(mc_dir) = &profile.minecraft_dir {
            println!("  Minecraft: {}", st.fg(GRAY, mc_dir));
        } else {
            println!("  {}", st.fg(YELLOW, "Папка Minecraft не указана (пункт 4 в главном меню)"));
        }
        println!();

        if instances.is_empty() {
            println!("  {}", st.fg(GRAY, "Мод-лоадеры не найдены."));
            println!("  {}", st.fg(GRAY, "Установите Fabric/Forge/Quilt/NeoForge в папку Minecraft."));
        } else {
            println!("  Найденные мод-лоадеры:");
            for (i, inst) in instances.iter().enumerate() {
                let color = match inst.loader_type {
                    modloader::ModLoaderType::Fabric => VIOLET,
                    modloader::ModLoaderType::Forge => RED,
                    modloader::ModLoaderType::Quilt => GREEN,
                    modloader::ModLoaderType::NeoForge => YELLOW,
                    modloader::ModLoaderType::Unknown => GRAY,
                };
                println!(
                    "  {}) {} {}  [MC {}]",
                    i + 1,
                    st.fg(color, inst.loader_type.as_str()),
                    st.bold(WHITE, &inst.version),
                    st.fg(GRAY, &inst.mc_version)
                );
                if !inst.installer_path.as_os_str().is_empty() {
                    println!("      Инсталлер: {}", st.fg(GRAY, inst.installer_path.display()));
                }
                println!("      Профиль: {}", st.fg(GRAY, inst.profile_dir.display()));
            }
        }
        println!();
        println!("  {} {}  {}", st.bold(VIOLET, "[R]"), st.bold(WHITE, "Пересканировать"), st.fg(GRAY, "обновить список"));
        println!("  {} {}  {}", st.bold(VIOLET, "[B]"), st.bold(WHITE, "Назад"), st.fg(GRAY, "к профилям"));
        println!();

        let Some(choice) = prompt("\n  Выбери [B]: ") else { return Ok(()); };
        match choice.to_uppercase().as_str() {
            "R" => {
                println!("\n  {}", st.fg(GRAY, "Сканирование..."));
                if let Some(mc_dir) = &profile.minecraft_dir {
                    instances = modloader::scan_mod_loaders(Path::new(mc_dir));
                    println!("  {}", st.fg(GREEN, &format!("Найдено: {}", instances.len())));
                } else {
                    println!("  {}", st.fg(RED, "Папка Minecraft не указана"));
                }
                let _ = pause();
            }
            "B" | "" => return Ok(()),
            _ => {
                println!("  {}", st.fg(YELLOW, "Введите R или B"));
                let _ = pause();
            }
        }
    }
}

/// Sub-menu for resource pack / shader pack management
fn resourcepack_menu(root: &Path, st: &Style, profiles: &mut profiles::Profiles) -> Result<(), String> {
    let current = profiles.get_current().cloned();
    let profile = current.as_ref().ok_or("No current profile")?;
    let mut mgr = resourcepack::ResourcePackManager::load(root);

    loop {
        clear();
        print!("\n{}", banner(st));
        println!("  {}", st.bold(WHITE, "РЕСУРС-ПАКИ / ШЕЙДЕРЫ"));
        println!("  {}", st.fg(DEEP, &"─".repeat(51)));
        println!();

        if let Some(mc_dir) = &profile.minecraft_dir {
            println!("  Minecraft: {}", st.fg(GRAY, mc_dir));
            // Auto-scan
            let added_rp = mgr.scan_resourcepacks_dir(Path::new(mc_dir));
            let added_sp = mgr.scan_shaderpacks_dir(Path::new(mc_dir));
            if added_rp > 0 || added_sp > 0 {
                println!("  {}", st.fg(GREEN, &format!("Автоскан: +{} ресурс-паков, +{} шейдеров", added_rp, added_sp)));
            }
        } else {
            println!("  {}", st.fg(YELLOW, "Папка Minecraft не указана (пункт 4 в главном меню)"));
        }
        println!();

        // Resource Packs
        println!("  {}", st.bold(VIOLET, "РЕСУРС-ПАКИ:"));
        if mgr.packs().is_empty() {
            println!("    {}", st.fg(GRAY, "(пусто)"));
        } else {
            for (i, pack) in mgr.packs().iter().enumerate() {
                let status = if pack.enabled { st.fg(GREEN, "✓") } else { st.fg(GRAY, "○") };
                let pri = if pack.priority > 0 { format!("#{}", pack.priority) } else { "".into() };
                println!(
                    "  {}{} {}) {} {} {}",
                    status,
                    pri,
                    i + 1,
                    st.bold(WHITE, &pack.name),
                    st.fg(GRAY, pack.format_size()),
                    st.fg(GRAY, pack.path.file_name().unwrap().to_string_lossy())
                );
                if let Some(desc) = &pack.description {
                    println!("      {}", st.fg(GRAY, desc));
                }
            }
        }
        println!();

        // Shader Packs
        println!("  {}", st.bold(VIOLET, "ШЕЙДЕРЫ:"));
        if mgr.shaders().is_empty() {
            println!("    {}", st.fg(GRAY, "(пусто)"));
        } else {
            for (i, shader) in mgr.shaders().iter().enumerate() {
                let status = if shader.enabled { st.fg(GREEN, "✓") } else { st.fg(GRAY, "○") };
                println!(
                    "  {} {}) {} {}",
                    status,
                    i + 1,
                    st.bold(WHITE, &shader.name),
                    st.fg(GRAY, shader.format_size())
                );
            }
        }
        println!();

        println!("  {} {}  {}", st.bold(VIOLET, "[1]"), st.bold(WHITE, "Вкл/Выкл ресурс-пак"), st.fg(GRAY, "по номеру"));
        println!("  {} {}  {}", st.bold(VIOLET, "[2]"), st.bold(WHITE, "Вкл/Выкл шейдер"), st.fg(GRAY, "по номеру"));
        println!("  {} {}  {}", st.bold(VIOLET, "[U]"), st.bold(WHITE, "Поднять приоритет"), st.fg(GRAY, "ресурс-пак выше"));
        println!("  {} {}  {}", st.bold(VIOLET, "[D]"), st.bold(WHITE, "Опустить приоритет"), st.fg(GRAY, "ресурс-пак ниже"));
        println!("  {} {}  {}", st.bold(VIOLET, "[A]"), st.bold(WHITE, "Добавить вручную"), st.fg(GRAY, "путь к .zip файлу"));
        println!("  {} {}  {}", st.bold(VIOLET, "[S]"), st.bold(WHITE, "Сканировать папки"), st.fg(GRAY, "resourcepacks/ shaderpacks/"));
        println!("  {} {}  {}", st.bold(VIOLET, "[R]"), st.bold(WHITE, "Удалить"), st.fg(GRAY, "по номеру"));
        println!("  {} {}  {}", st.bold(VIOLET, "[B]"), st.bold(WHITE, "Назад"), st.fg(GRAY, "к профилям"));
        println!();

        let Some(choice) = prompt("\n  Выбери [B]: ") else { return Ok(()); };
        match choice.to_uppercase().as_str() {
            "1" => {
                if mgr.packs().is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет ресурс-паков"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер ресурс-пака: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= mgr.packs().len() {
                        let id = mgr.packs()[idx - 1].id.clone();
                        mgr.toggle_pack(&id)?;
                        mgr.save(root)?;
                        println!("  {}", st.fg(GREEN, "Статус изменен"));
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "2" => {
                if mgr.shaders().is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет шейдеров"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер шейдера: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= mgr.shaders().len() {
                        let id = mgr.shaders()[idx - 1].id.clone();
                        mgr.toggle_shader(&id)?;
                        mgr.save(root)?;
                        println!("  {}", st.fg(GREEN, "Статус изменен"));
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "U" => {
                if mgr.packs().is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет ресурс-паков"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер ресурс-пака для подъема: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= mgr.packs().len() {
                        let id = mgr.packs()[idx - 1].id.clone();
                        mgr.move_pack_up(&id)?;
                        mgr.save(root)?;
                        println!("  {}", st.fg(GREEN, "Приоритет поднят"));
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "D" => {
                if mgr.packs().is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет ресурс-паков"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер ресурс-пака для опускания: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= mgr.packs().len() {
                        let id = mgr.packs()[idx - 1].id.clone();
                        mgr.move_pack_down(&id)?;
                        mgr.save(root)?;
                        println!("  {}", st.fg(GREEN, "Приоритет опущен"));
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "A" => {
                let Some(path) = prompt("\n  Путь к .zip файлу: ") else { continue };
                let path = Path::new(path.trim_matches('"'));
                if !path.exists() || path.extension().is_none_or(|e| e != "zip") {
                    println!("  {}", st.fg(RED, "Файл не найден или не .zip"));
                    let _ = pause();
                    continue;
                }
                let Some(id) = prompt("  ID (латиница, цифры, -, _): ") else { continue };
                if id.is_empty() || !resourcepack::ResourcePack::validate_id(&id) {
                    println!("  {}", st.fg(RED, "Неверный ID"));
                    let _ = pause();
                    continue;
                }
                let Some(name) = prompt("  Имя: ") else { continue };
                if name.is_empty() {
                    println!("  {}", st.fg(RED, "Имя не может быть пустым"));
                    let _ = pause();
                    continue;
                }
                let mut pack = resourcepack::ResourcePack::new(id, name, path.to_path_buf());
                // Try to read pack format
                if let Ok(format) = resourcepack::read_pack_format(path) {
                    pack.pack_format = Some(format);
                }
                mgr.add_pack(pack)?;
                mgr.save(root)?;
                println!("  {}", st.fg(GREEN, "Ресурс-пак добавлен"));
                let _ = pause();
            }
            "S" => {
                if let Some(mc_dir) = &profile.minecraft_dir {
                    println!("\n  {}", st.fg(GRAY, "Сканирование..."));
                    let added_rp = mgr.scan_resourcepacks_dir(Path::new(mc_dir));
                    let added_sp = mgr.scan_shaderpacks_dir(Path::new(mc_dir));
                    mgr.save(root)?;
                    println!("  {}", st.fg(GREEN, &format!("Добавлено: {} ресурс-паков, {} шейдеров", added_rp, added_sp)));
                } else {
                    println!("  {}", st.fg(RED, "Папка Minecraft не указана"));
                }
                let _ = pause();
            }
            "R" => {
                if mgr.packs().is_empty() && mgr.shaders().is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет паков для удаления"));
                    let _ = pause();
                    continue;
                }
                println!("  1) Ресурс-пак");
                println!("  2) Шейдер");
                let Some(t) = prompt("\n  Тип (1/2): ") else { continue };
                match t.trim() {
                    "1" => {
                        if mgr.packs().is_empty() {
                            println!("  {}", st.fg(YELLOW, "Нет ресурс-паков"));
                            let _ = pause();
                            continue;
                        }
                        let Some(input) = prompt("\n  Номер: ") else { continue };
                        if let Ok(idx) = input.trim().parse::<usize>() {
                            if idx > 0 && idx <= mgr.packs().len() {
                                let id = mgr.packs()[idx - 1].id.clone();
                                let confirm = prompt(&format!("  Удалить '{}'? (y/N): ", mgr.packs()[idx - 1].name));
                                if confirm.as_deref().map(|c| c.to_lowercase() == "y").unwrap_or(false) {
                                    mgr.remove_pack(&id)?;
                                    mgr.save(root)?;
                                    println!("  {}", st.fg(GREEN, "Удалено"));
                                }
                            } else {
                                println!("  {}", st.fg(RED, "Неверный номер"));
                            }
                        } else {
                            println!("  {}", st.fg(RED, "Введите число"));
                        }
                    }
                    "2" => {
                        if mgr.shaders().is_empty() {
                            println!("  {}", st.fg(YELLOW, "Нет шейдеров"));
                            let _ = pause();
                            continue;
                        }
                        let Some(input) = prompt("\n  Номер: ") else { continue };
                        if let Ok(idx) = input.trim().parse::<usize>() {
                            if idx > 0 && idx <= mgr.shaders().len() {
                                let id = mgr.shaders()[idx - 1].id.clone();
                                let confirm = prompt(&format!("  Удалить '{}'? (y/N): ", mgr.shaders()[idx - 1].name));
                                if confirm.as_deref().map(|c| c.to_lowercase() == "y").unwrap_or(false) {
                                    mgr.remove_shader(&id)?;
                                    mgr.save(root)?;
                                    println!("  {}", st.fg(GREEN, "Удалено"));
                                }
                            } else {
                                println!("  {}", st.fg(RED, "Неверный номер"));
                            }
                        } else {
                            println!("  {}", st.fg(RED, "Введите число"));
                        }
                    }
                    _ => println!("  {}", st.fg(RED, "Неверный выбор")),
                }
                let _ = pause();
            }
            "B" | "" => return Ok(()),
            _ => {
                println!("  {}", st.fg(YELLOW, "Введите 1, 2, U, D, A, S, R или B"));
                let _ = pause();
            }
        }
    }
}

/// Sub-menu for performance optimization
fn performance_menu(root: &Path, st: &Style, profiles: &mut profiles::Profiles, perf_config: &performance::PerformanceConfig) -> Result<(), String> {
    let current = profiles.get_current().cloned();
    let profile = current.as_ref().ok_or("No current profile")?;
    let mut perf_config = performance::PerformanceConfig::load(root);

    // Detect system info
    let sys_mem = performance::SystemMemory::detect();
    let java_info = performance::JavaInfo::detect();

    loop {
        clear();
        print!("\n{}", banner(st));
        println!("  {}", st.bold(WHITE, "ПРОИЗВОДИТЕЛЬНОСТЬ / PERFORMANCE"));
        println!("  {}", st.fg(DEEP, &"─".repeat(51)));
        println!();

        // System info
        println!("  {}", st.bold(VIOLET, "СИСТЕМА:"));
        println!("    RAM: {} / {} доступно", st.fg(WHITE, sys_mem.format_total()), st.fg(GREEN, sys_mem.format_available()));
        println!("    Рекомендуемая куча: {}", st.fg(GREEN, &sys_mem.recommended_heap));
        
        if let Some(java) = &java_info {
            println!("    Java: {} {} ({})", st.fg(WHITE, &java.vendor), st.fg(GREEN, &java.version), st.fg(GRAY, java.path.display()));
            println!("    GC: {}", st.fg(GREEN, java.recommended_gc()));
        } else {
            println!("    {}", st.fg(RED, "Java не найдена! Установите JDK 21+"));
        }
        println!();

        // Current profile
        println!("  {}", st.bold(VIOLET, "ТЕКУЩИЙ ПРОФИЛЬ:"));
        println!("    Профиль запуска: {}", st.fg(GREEN, perf_config.profile.as_str()));
        println!("    Авто RAM: {}", if perf_config.auto_ram_detection { st.fg(GREEN, "ВКЛ") } else { st.fg(RED, "ВЫКЛ") });
        if let Some(heap) = &perf_config.force_heap_size {
            println!("    Фиксированная куча: {}", st.fg(YELLOW, heap));
        }
        println!("    Оптимизация паков: {}", if perf_config.enable_resource_pack_optimization { st.fg(GREEN, "ВКЛ") } else { st.fg(RED, "ВЫКЛ") });
        
        // Show JVM args preview
        let args = perf_config.get_jvm_args();
        println!("\n  {}", st.bold(VIOLET, "JVM ARGS (preview):"));
        for arg in &args {
            println!("    {}", st.fg(GRAY, arg));
        }
        if !perf_config.custom_jvm_args.is_empty() {
            println!("    {}", st.fg(YELLOW, "(+ custom args)"));
        }
        println!();

        // Menu
        println!("  {} {}  {}", st.bold(VIOLET, "[1]"), st.bold(WHITE, "Профиль: Performance"), st.fg(GRAY, "макс FPS"));
        println!("  {} {}  {}", st.bold(VIOLET, "[2]"), st.bold(WHITE, "Профиль: Balanced"), st.fg(GRAY, "сбалансированно (по умолч.)"));
        println!("  {} {}  {}", st.bold(VIOLET, "[3]"), st.bold(WHITE, "Профиль: Quality"), st.fg(GRAY, "лучшее качество"));
        println!("  {} {}  {}", st.bold(VIOLET, "[4]"), st.bold(WHITE, "Профиль: Custom"), st.fg(GRAY, "свои аргументы"));
        println!("  {} {}  {}", st.bold(VIOLET, "[A]"), st.bold(WHITE, "Авто RAM"), st.fg(GRAY, "вкл/выкл автоопределение"));
        println!("  {} {}  {}", st.bold(VIOLET, "[H]"), st.bold(WHITE, "Фикс. куча"), st.fg(GRAY, "задать -Xmx вручную"));
        println!("  {} {}  {}", st.bold(VIOLET, "[J]"), st.bold(WHITE, "Java путь"), st.fg(GRAY, "указать java.exe"));
        println!("  {} {}  {}", st.bold(VIOLET, "[C]"), st.bold(WHITE, "Custom args"), st.fg(GRAY, "добавить свои -XX:..."));
        println!("  {} {}  {}", st.bold(VIOLET, "[O]"), st.bold(WHITE, "Оптимизация паков"), st.fg(GRAY, "вкл/выкл авто-оптимизацию"));
        println!("  {} {}  {}", st.bold(VIOLET, "[R]"), st.bold(WHITE, "Запуск оптимизации"), st.fg(GRAY, "сжать PNG в resourcepacks"));
        println!("  {} {}  {}", st.bold(VIOLET, "[B]"), st.bold(WHITE, "Назад"), st.fg(GRAY, "к профилям"));
        println!();

        let Some(choice) = prompt("\n  Выбери [B]: ") else { return Ok(()); };
        match choice.to_uppercase().as_str() {
            "1" => {
                perf_config.profile = performance::LaunchProfile::Performance;
                perf_config.save(root)?;
                println!("  {}", st.fg(GREEN, "Профиль: Performance (макс FPS)"));
                let _ = pause();
            }
            "2" => {
                perf_config.profile = performance::LaunchProfile::Balanced;
                perf_config.save(root)?;
                println!("  {}", st.fg(GREEN, "Профиль: Balanced (сбалансированно)"));
                let _ = pause();
            }
            "3" => {
                perf_config.profile = performance::LaunchProfile::Quality;
                perf_config.save(root)?;
                println!("  {}", st.fg(GREEN, "Профиль: Quality (лучшее качество)"));
                let _ = pause();
            }
            "4" => {
                perf_config.profile = performance::LaunchProfile::Custom;
                perf_config.save(root)?;
                println!("  {}", st.fg(GREEN, "Профиль: Custom (используйте [C] для аргументов)"));
                let _ = pause();
            }
            "A" => {
                perf_config.auto_ram_detection = !perf_config.auto_ram_detection;
                perf_config.save(root)?;
                println!("  {}", st.fg(GREEN, &format!("Авто RAM: {}", if perf_config.auto_ram_detection { "ВКЛ" } else { "ВЫКЛ" })));
                let _ = pause();
            }
            "H" => {
                println!("\n  Текущая: {}", perf_config.force_heap_size.as_deref().unwrap_or("авто"));
                println!("  Примеры: 4G, 6G, 8G, 512M");
                let Some(input) = prompt("  Новая куча (пусто = авто): ") else { continue };
                if input.trim().is_empty() {
                    perf_config.force_heap_size = None;
                    println!("  {}", st.fg(GREEN, "Сброшено на авто"));
                } else {
                    perf_config.force_heap_size = Some(input.trim().to_uppercase());
                    println!("  {}", st.fg(GREEN, &format!("Куча установлена: {}", perf_config.force_heap_size.as_ref().unwrap())));
                }
                perf_config.save(root)?;
                let _ = pause();
            }
            "J" => {
                println!("\n  Текущая: {}", perf_config.java_path_override.as_ref().map(|p| p.display().to_string()).unwrap_or("авто".into()));
                let Some(input) = prompt("  Путь к java.exe (пусто = авто): ") else { continue };
                if input.trim().is_empty() {
                    perf_config.java_path_override = None;
                    println!("  {}", st.fg(GREEN, "Сброшено на автоопределение"));
                } else {
                    let path = Path::new(input.trim_matches('"'));
                    if path.exists() {
                        perf_config.java_path_override = Some(path.to_path_buf());
                        println!("  {}", st.fg(GREEN, "Путь установлен"));
                    } else {
                        println!("  {}", st.fg(RED, "Файл не найден"));
                    }
                }
                perf_config.save(root)?;
                let _ = pause();
            }
            "C" => {
                println!("\n  Текущие custom args: {}", if perf_config.custom_jvm_args.is_empty() { "нет".into() } else { perf_config.custom_jvm_args.join(" ") });
                println!("  Пример: -XX:+UseZGC -XX:+UnlockExperimentalVMOptions");
                let Some(input) = prompt("  Аргументы (через пробел, пусто = очистить): ") else { continue };
                if input.trim().is_empty() {
                    perf_config.custom_jvm_args.clear();
                    println!("  {}", st.fg(GREEN, "Custom args очищены"));
                } else {
                    perf_config.custom_jvm_args = input.trim().split_whitespace().map(|s| s.to_string()).collect();
                    println!("  {}", st.fg(GREEN, &format!("Добавлено: {}", perf_config.custom_jvm_args.join(" "))));
                }
                perf_config.save(root)?;
                let _ = pause();
            }
            "O" => {
                perf_config.enable_resource_pack_optimization = !perf_config.enable_resource_pack_optimization;
                perf_config.save(root)?;
                println!("  {}", st.fg(GREEN, &format!("Оптимизация паков: {}", if perf_config.enable_resource_pack_optimization { "ВКЛ" } else { "ВЫКЛ" })));
                let _ = pause();
            }
            "R" => {
                if let Some(mc_dir) = &profile.minecraft_dir {
                    println!("\n  {}", st.fg(GRAY, "Оптимизация resourcepacks..."));
                    match performance::ResourcePackOptimizer::optimize_folder(&Path::new(mc_dir).join("resourcepacks")) {
                        Ok(results) => {
                            let total_saved: u64 = results.iter().map(|r| r.bytes_saved).sum();
                            let total_packs = results.len();
                            if total_packs > 0 {
                                println!("  {}", st.fg(GREEN, &format!("Оптимизировано паков: {}", total_packs)));
                                println!("  {}", st.fg(GREEN, &format!("Экономия: {}", performance::format_bytes(total_saved))));
                                for r in &results {
                                    println!("    - {}: -{} ({:.1}%)", r.format_saved(), r.bytes_saved, r.savings_percent());
                                }
                            } else {
                                println!("  {}", st.fg(YELLOW, "Нет паков для оптимизации или экономия < 1KB"));
                            }
                        }
                        Err(e) => println!("  {}", st.fg(RED, &format!("Ошибка: {}", e))),
                    }
                } else {
                    println!("  {}", st.fg(RED, "Папка Minecraft не указана (пункт 4 в главном меню)"));
                }
                let _ = pause();
            }
            "B" | "" => return Ok(()),
            _ => {
                println!("  {}", st.fg(YELLOW, "Введите 1-4, A, H, J, C, O, R или B"));
                let _ = pause();
            }
        }
    }
}

/// Sub-menu for UX settings
fn ux_menu(root: &Path, st: &Style, profiles: &mut profiles::Profiles, perf_config: &performance::PerformanceConfig) -> Result<(), String> {
    let mut ux_config = ux::UxConfig::load(root);
    let translations = ux::Translations::load(ux_config.language);

    loop {
        clear();
        print!("\n{}", banner(st));
        println!("  {}", st.bold(WHITE, &translations.t("menu.performance"))); // Reuse "Performance" for UX title
        println!("  {}", st.fg(DEEP, &"─".repeat(51)));
        println!();

        println!("  {}", st.bold(VIOLET, "ЯЗЫК / LANGUAGE:"));
        let current_lang = match ux_config.language {
            ux::Language::English => "English",
            ux::Language::Vietnamese => "Tiếng Việt",
        };
        println!("    Текущий: {}", st.fg(GREEN, current_lang));
        println!("    [1] English");
        println!("    [2] Tiếng Việt");
        println!();

        println!("  {}", st.bold(VIOLET, "ТЕМА / THEME:"));
        println!("    [3] Dark (default)");
        println!("    [4] Light");
        println!("    [5] High Contrast");
        println!();

        println!("  {}", st.bold(VIOLET, "НАСТРОЙКИ ИНТЕРФЕЙСА:"));
        println!("    [A] Анимации: {}", if ux_config.animations_enabled { st.fg(GREEN, "ВКЛ") } else { st.fg(RED, "ВЫКЛ") });
        println!("    [C] Компактный режим: {}", if ux_config.compact_mode { st.fg(GREEN, "ВКЛ") } else { st.fg(RED, "ВЫКЛ") });
        println!("    [T] Таймстампы в логах: {}", if ux_config.show_timestamps { st.fg(GREEN, "ВКЛ") } else { st.fg(RED, "ВЫКЛ") });
        println!("    [S] Автосохранение: {}", if ux_config.auto_save_settings { st.fg(GREEN, "ВКЛ") } else { st.fg(RED, "ВЫКЛ") });
        println!("    [D] Подтверждение опасных действий: {}", if ux_config.confirm_destructive_actions { st.fg(GREEN, "ВКЛ") } else { st.fg(RED, "ВЫКЛ") });
        println!();

        println!("  {}", st.bold(VIOLET, "УРОВЕНЬ ЛОГИРОВАНИЯ:"));
        let log_level = match ux_config.log_level {
            ux::LogLevel::Debug => "Debug",
            ux::LogLevel::Info => "Info",
            ux::LogLevel::Warning => "Warning",
            ux::LogLevel::Error => "Error",
        };
        println!("    Текущий: {}", st.fg(GREEN, log_level));
        println!("    [L] Циклически сменить");
        println!();

        println!("  {}", st.bold(VIOLET, "ПЛАГИНЫ / PLUGINS:"));
        let manifest = ux::PluginManifest::load(root);
        println!("    Установлено: {}", st.fg(GREEN, manifest.plugins.len()));
        println!("    [P] Управление плагинами");
        println!();

        println!("  {}", st.bold(VIOLET, "ПРОСМОТР ЛОГОВ:"));
        println!("    [V] Открыть log viewer");
        println!();

        println!("  {} {}  {}", st.bold(VIOLET, "[R]"), st.bold(WHITE, "Сбросить на дефолт"), st.fg(GRAY, "все настройки UX"));
        println!("  {} {}  {}", st.bold(VIOLET, "[B]"), st.bold(WHITE, "Назад"), st.fg(GRAY, "к профилям"));
        println!();

        let Some(choice) = prompt("\n  Выбери [B]: ") else { return Ok(()); };
        match choice.to_uppercase().as_str() {
            "1" => {
                ux_config.language = ux::Language::English;
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, "Язык: English"));
                let _ = pause();
            }
            "2" => {
                ux_config.language = ux::Language::Vietnamese;
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, "Язык: Tiếng Việt"));
                let _ = pause();
            }
            "3" => {
                ux_config.theme = "Dark".into();
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, "Тема: Dark"));
                let _ = pause();
            }
            "4" => {
                ux_config.theme = "Light".into();
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, "Тема: Light"));
                let _ = pause();
            }
            "5" => {
                ux_config.theme = "High Contrast".into();
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, "Тема: High Contrast"));
                let _ = pause();
            }
            "A" => {
                ux_config.animations_enabled = !ux_config.animations_enabled;
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, &format!("Анимации: {}", if ux_config.animations_enabled { "ВКЛ" } else { "ВЫКЛ" })));
                let _ = pause();
            }
            "C" => {
                ux_config.compact_mode = !ux_config.compact_mode;
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, &format!("Компактный режим: {}", if ux_config.compact_mode { "ВКЛ" } else { "ВЫКЛ" })));
                let _ = pause();
            }
            "T" => {
                ux_config.show_timestamps = !ux_config.show_timestamps;
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, &format!("Таймстампы: {}", if ux_config.show_timestamps { "ВКЛ" } else { "ВЫКЛ" })));
                let _ = pause();
            }
            "S" => {
                ux_config.auto_save_settings = !ux_config.auto_save_settings;
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, &format!("Автосохранение: {}", if ux_config.auto_save_settings { "ВКЛ" } else { "ВЫКЛ" })));
                let _ = pause();
            }
            "D" => {
                ux_config.confirm_destructive_actions = !ux_config.confirm_destructive_actions;
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, &format!("Подтверждения: {}", if ux_config.confirm_destructive_actions { "ВКЛ" } else { "ВЫКЛ" })));
                let _ = pause();
            }
            "L" => {
                ux_config.log_level = match ux_config.log_level {
                    ux::LogLevel::Debug => ux::LogLevel::Info,
                    ux::LogLevel::Info => ux::LogLevel::Warning,
                    ux::LogLevel::Warning => ux::LogLevel::Error,
                    ux::LogLevel::Error => ux::LogLevel::Debug,
                };
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, &format!("Log level: {:?}", ux_config.log_level)));
                let _ = pause();
            }
            "P" => {
                plugin_manager_menu(root, st, &translations)?;
            }
            "V" => {
                log_viewer_menu(root, st, &translations)?;
            }
            "R" => {
                ux_config = ux::UxConfig::default();
                ux_config.save(root)?;
                println!("  {}", st.fg(GREEN, "Настройки UX сброшены на дефолт"));
                let _ = pause();
            }
            "B" | "" => return Ok(()),
            _ => {
                println!("  {}", st.fg(YELLOW, "Введите 1-5, A, C, T, S, D, L, P, V, R или B"));
                let _ = pause();
            }
        }
    }
}

/// Plugin manager sub-menu
fn plugin_manager_menu(root: &Path, st: &Style, translations: &ux::Translations) -> Result<(), String> {
    let mut manifest = ux::PluginManifest::load(root);

    loop {
        clear();
        print!("\n{}", banner(st));
        println!("  {}", st.bold(WHITE, "УПРАВЛЕНИЕ ПЛАГИНАМИ"));
        println!("  {}", st.fg(DEEP, &"─".repeat(51)));
        println!();

        if manifest.plugins.is_empty() {
            println!("  {}", st.fg(GRAY, "Плагинов нет. Добавьте плагин в папку plugins/"));
        } else {
            for (i, plugin) in manifest.plugins.iter().enumerate() {
                let status = if plugin.enabled { st.fg(GREEN, "●") } else { st.fg(RED, "○") };
                println!("  {}) {} {} v{}", i + 1, status, st.bold(WHITE, &plugin.name), st.fg(GRAY, &plugin.version));
                println!("      ID: {} | Author: {}", st.fg(GRAY, &plugin.id), st.fg(GRAY, &plugin.author));
                println!("      {}", st.fg(GRAY, &plugin.description));
            }
        }
        println!();
        println!("  {} {}  {}", st.bold(VIOLET, "[A]"), st.bold(WHITE, "Добавить плагин"), st.fg(GRAY, "из файла/папки"));
        println!("  {} {}  {}", st.bold(VIOLET, "[E]"), st.bold(WHITE, "Вкл/Выкл"), st.fg(GRAY, "по номеру"));
        println!("  {} {}  {}", st.bold(VIOLET, "[D]"), st.bold(WHITE, "Удалить"), st.fg(GRAY, "по номеру"));
        println!("  {} {}  {}", st.bold(VIOLET, "[B]"), st.bold(WHITE, "Назад"), st.fg(GRAY, "к UX меню"));
        println!();

        let Some(choice) = prompt("\n  Выбери [B]: ") else { return Ok(()); };
        match choice.to_uppercase().as_str() {
            "A" => {
                println!("\n  {}", st.fg(GRAY, "Функция в разработке. Положите плагин в plugins/"));
                let _ = pause();
            }
            "E" => {
                if manifest.plugins.is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет плагинов"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер плагина: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= manifest.plugins.len() {
                        manifest.plugins[idx - 1].enabled = !manifest.plugins[idx - 1].enabled;
                        manifest.save(root)?;
                        println!("  {}", st.fg(GREEN, "Статус изменен"));
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "D" => {
                if manifest.plugins.is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет плагинов"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер плагина: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= manifest.plugins.len() {
                        let name = manifest.plugins[idx - 1].name.clone();
                        let confirm = prompt(&format!("  Удалить '{}'? (y/N): ", name));
                        if confirm.as_deref().map(|c| c.to_lowercase() == "y").unwrap_or(false) {
                            manifest.plugins.remove(idx - 1);
                            manifest.save(root)?;
                            println!("  {}", st.fg(GREEN, "Плагин удален"));
                        }
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "B" | "" => return Ok(()),
            _ => {
                println!("  {}", st.fg(YELLOW, "Введите A, E, D или B"));
                let _ = pause();
            }
        }
    }
}

/// Log viewer sub-menu
fn log_viewer_menu(root: &Path, st: &Style, translations: &ux::Translations) -> Result<(), String> {
    let mut viewer = ux::LogViewer::new(500);
    
    // Load recent logs from files
    let logs_dir = root.join(ux::LOGS_DIR);
    if logs_dir.exists() {
        for entry in fs::read_dir(&logs_dir).ok().into_iter().flatten() {
            let entry = entry.ok().and_then(|e| e.ok());
            if let Some(e) = entry {
                if e.path().extension().is_some_and(|ext| ext == "log") {
                    if let Ok(content) = fs::read_to_string(e.path()) {
                        for line in content.lines().rev().take(100) {
                            if !line.trim().is_empty() {
                                viewer.add(ux::LogLevel::Info, "file", line);
                            }
                        }
                    }
                }
            }
        }
    }

    loop {
        clear();
        print!("\n{}", banner(st));
        println!("  {}", st.bold(WHITE, "ПРОСМОТР ЛОГОВ / LOG VIEWER"));
        println!("  {}", st.fg(DEEP, &"─".repeat(51)));
        println!();

        let entries = viewer.get_filtered();
        if entries.is_empty() {
            println!("  {}", st.fg(GRAY, "Логов нет"));
        } else {
            println!("  Показано: {} записей", entries.len());
            for entry in entries.iter().rev().take(30) {
                let level_color = match entry.level {
                    ux::LogLevel::Debug => GRAY,
                    ux::LogLevel::Info => GREEN,
                    ux::LogLevel::Warning => YELLOW,
                    ux::LogLevel::Error => RED,
                };
                let time = chrono::DateTime::<chrono::Local>::from(std::time::UNIX_EPOCH + std::time::Duration::from_secs(entry.timestamp))
                    .format("%H:%M:%S");
                println!("  {} [{}] {} {}: {}", 
                    st.fg(GRAY, time),
                    st.fg(level_color, format!("{:?}", entry.level)),
                    st.fg(GRAY, &entry.module),
                    entry.message
                );
            }
        }
        println!();
        println!("  {} {}  {}", st.bold(VIOLET, "[F]"), st.bold(WHITE, "Фильтр уровня"), st.fg(GRAY, "Debug/Info/Warning/Error"));
        println!("  {} {}  {}", st.bold(VIOLET, "[M]"), st.bold(WHITE, "Фильтр модуля"), st.fg(GRAY, "поиск по названию"));
        println!("  {} {}  {}", st.bold(VIOLET, "[C]"), st.bold(WHITE, "Очистить фильтры"), st.fg(GRAY, "сбросить"));
        println!("  {} {}  {}", st.bold(VIOLET, "[R]"), st.bold(WHITE, "Обновить"), st.fg(GRAY, "перечитать файлы"));
        println!("  {} {}  {}", st.bold(VIOLET, "[B]"), st.bold(WHITE, "Назад"), st.fg(GRAY, "к UX меню"));
        println!();

        let Some(choice) = prompt("\n  Выбери [B]: ") else { return Ok(()); };
        match choice.to_uppercase().as_str() {
            "F" => {
                println!("\n  Уровни: Debug, Info, Warning, Error");
                let Some(input) = prompt("  Уровень (пусто = все): ") else { continue };
                viewer.filter_level = match input.to_lowercase().as_str() {
                    "debug" => Some(ux::LogLevel::Debug),
                    "info" => Some(ux::LogLevel::Info),
                    "warning" => Some(ux::LogLevel::Warning),
                    "error" => Some(ux::LogLevel::Error),
                    _ => None,
                };
            }
            "M" => {
                let Some(input) = prompt("\n  Модуль (пусто = все): ") else { continue };
                viewer.filter_module = if input.trim().is_empty() { None } else { Some(input.trim().to_string()) };
            }
            "C" => {
                viewer.filter_level = None;
                viewer.filter_module = None;
            }
            "R" => {
                // Reload logs
                viewer = ux::LogViewer::new(500);
                let logs_dir = root.join(ux::LOGS_DIR);
                if logs_dir.exists() {
                    for entry in fs::read_dir(&logs_dir).ok().into_iter().flatten() {
                        let entry = entry.ok().and_then(|e| e.ok());
                        if let Some(e) = entry {
                            if e.path().extension().is_some_and(|ext| ext == "log") {
                                if let Ok(content) = fs::read_to_string(e.path()) {
                                    for line in content.lines().rev().take(100) {
                                        if !line.trim().is_empty() {
                                            viewer.add(ux::LogLevel::Info, "file", line);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            "B" | "" => return Ok(()),
            _ => {
                println!("  {}", st.fg(YELLOW, "Введите F, M, C, R или B"));
                let _ = pause();
            }
        }
    }
}

/// Sub-menu for server browser
fn server_menu(root: &Path, st: &Style) -> Result<(), String> {
    let mut servers = servers::ServerList::load(root);

    loop {
        clear();
        print!("\n{}", banner(st));
        println!("  {}", st.bold(WHITE, "БРАУЗЕР СЕРВЕРОВ"));
        println!("  {}", st.fg(DEEP, &"─".repeat(51)));
        println!();

        if servers.list().is_empty() {
            println!("  {}", st.fg(GRAY, "Серверов нет. Добавьте свой сервер."));
        } else {
            println!("  Ваши серверы:");
            for (i, s) in servers.list().iter().enumerate() {
                let fav = if s.favorite { st.fg(YELLOW, "★ ") } else { "  ".into() };
                let ping = s.last_ping.map(|p| format!("{}ms", p)).unwrap_or("?".into());
                let status = if s.last_ping.is_some() { st.fg(GREEN, "●") } else { st.fg(RED, "○") };
                println!(
                    "  {}{} {}) {} {}",
                    fav,
                    status,
                    i + 1,
                    st.bold(WHITE, &s.name),
                    st.fg(GRAY, &format!("({})", s.address))
                );
                if let Some(desc) = &s.description {
                    println!("      {}", st.fg(GRAY, desc));
                }
                println!("      Ping: {}  |  Версия: {}  |  Игроки: {}",
                    st.fg(GRAY, ping),
                    st.fg(GRAY, s.version.as_deref().unwrap_or("?")),
                    st.fg(GRAY, s.players.as_deref().unwrap_or("?")),
                );
            }
        }
        println!();
        println!("  {} {}  {}", st.bold(VIOLET, "[A]"), st.bold(WHITE, "Добавить сервер"), st.fg(GRAY, "новый сервер"));
        println!("  {} {}  {}", st.bold(VIOLET, "[E]"), st.bold(WHITE, "Редактировать"), st.fg(GRAY, "выбрать номер"));
        println!("  {} {}  {}", st.bold(VIOLET, "[F]"), st.bold(WHITE, "Избранное"), st.fg(GRAY, "переключить звезду"));
        println!("  {} {}  {}", st.bold(VIOLET, "[P]"), st.bold(WHITE, "Пинг всех"), st.fg(GRAY, "проверить доступность"));
        println!("  {} {}  {}", st.bold(VIOLET, "[D]"), st.bold(WHITE, "Удалить"), st.fg(GRAY, "выбрать номер"));
        println!("  {} {}  {}", st.bold(VIOLET, "[C]"), st.bold(WHITE, "Подключиться"), st.fg(GRAY, "скопировать адрес в буфер"));
        println!("  {} {}  {}", st.bold(VIOLET, "[B]"), st.bold(WHITE, "Назад"), st.fg(GRAY, "в главное меню"));
        println!();

        let Some(choice) = prompt("\n  Выбери [B]: ") else { return Ok(()); };
        match choice.to_uppercase().as_str() {
            "A" => {
                let Some(id) = prompt("\n  ID сервера (латиница, цифры, -, _): ") else { continue };
                if id.is_empty() || !servers::Server::validate_id(&id) {
                    println!("  {}", st.fg(RED, "Неверный ID"));
                    let _ = pause();
                    continue;
                }
                if servers.list().iter().any(|s| s.id == id) {
                    println!("  {}", st.fg(RED, "Такой ID уже есть"));
                    let _ = pause();
                    continue;
                }
                let Some(name) = prompt("  Имя сервера: ") else { continue };
                if name.is_empty() {
                    println!("  {}", st.fg(RED, "Имя не может быть пустым"));
                    let _ = pause();
                    continue;
                }
                let Some(addr) = prompt("  Адрес (host:port или host): ") else { continue };
                if addr.is_empty() || !servers::Server::validate_address(&addr) {
                    println!("  {}", st.fg(RED, "Неверный адрес (пример: mc.example.com:25565)"));
                    let _ = pause();
                    continue;
                }
                let Some(desc) = prompt("  Описание (опционально): ") else { continue };
                let mut server = servers::Server::new(id, name, addr);
                server.description = if desc.is_empty() { None } else { Some(desc) };
                servers.add(server)?;
                servers.save(root)?;
                println!("  {}", st.fg(GREEN, "Сервер добавлен"));
                let _ = pause();
            }
            "E" => {
                if servers.list().is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет серверов для редактирования"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер сервера: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= servers.list().len() {
                        let id = servers.list()[idx - 1].id.clone();
                        if let Some(s) = servers.get_mut(&id) {
                            let Some(name) = prompt(&format!("  Новое имя (текущее: {}): ", s.name)) else { continue };
                            if !name.is_empty() { s.name = name; }
                            let Some(addr) = prompt(&format!("  Новый адрес (текущий: {}): ", s.address)) else { continue };
                            if !addr.is_empty() && servers::Server::validate_address(&addr) { s.address = addr; }
                            let Some(desc) = prompt(&format!("  Новое описание (текущее: {}): ", s.description.as_deref().unwrap_or(""))) else { continue };
                            s.description = if desc.is_empty() { None } else { Some(desc) };
                            servers.save(root)?;
                            println!("  {}", st.fg(GREEN, "Сервер обновлен"));
                        }
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "F" => {
                if servers.list().is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет серверов"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер сервера: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= servers.list().len() {
                        let id = servers.list()[idx - 1].id.clone();
                        servers.toggle_favorite(&id)?;
                        servers.save(root)?;
                        println!("  {}", st.fg(GREEN, "Избранное обновлено"));
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "P" => {
                if servers.list().is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет серверов для пинга"));
                    let _ = pause();
                    continue;
                }
                println!("\n  {}", st.fg(GRAY, "Проверка серверов..."));
                let results = servers.ping_all();
                for (id, result) in results {
                    if let Some(s) = servers.get(&id) {
                        match result {
                            Ok(ping) => println!("  {} {} — {}ms", st.fg(GREEN, "✓"), s.name, ping),
                            Err(e) => println!("  {} {} — {}", st.fg(RED, "✗"), s.name, e),
                        }
                    }
                }
                servers.save(root)?;
                let _ = pause();
            }
            "D" => {
                if servers.list().is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет серверов для удаления"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер сервера: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= servers.list().len() {
                        let id = servers.list()[idx - 1].id.clone();
                        let name = servers.list()[idx - 1].name.clone();
                        let confirm = prompt(&format!("  Удалить '{}'? (y/N): ", name));
                        if confirm.as_deref().map(|c| c.to_lowercase() == "y").unwrap_or(false) {
                            servers.remove(&id)?;
                            servers.save(root)?;
                            println!("  {}", st.fg(GREEN, "Сервер удален"));
                        }
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "C" => {
                if servers.list().is_empty() {
                    println!("  {}", st.fg(YELLOW, "Нет серверов"));
                    let _ = pause();
                    continue;
                }
                let Some(input) = prompt("\n  Номер сервера для копирования адреса: ") else { continue };
                if let Ok(idx) = input.trim().parse::<usize>() {
                    if idx > 0 && idx <= servers.list().len() {
                        let addr = &servers.list()[idx - 1].address;
                        // Copy to clipboard (Windows)
                        #[cfg(windows)]
                        {
                            use std::process::Command;
                            let mut cmd = Command::new("cmd");
                            cmd.args(["/C", "echo", addr, "|", "clip"]);
                            if cmd.status().is_ok() {
                                println!("  {}", st.fg(GREEN, &format!("Адрес скопирован: {}", addr)));
                            } else {
                                println!("  {}", st.fg(YELLOW, &format!("Адрес: {} (не удалось скопировать)", addr)));
                            }
                        }
                        #[cfg(not(windows))]
                        {
                            println!("  {}", st.fg(GRAY, &format!("Адрес: {} (скопируйте вручную)", addr)));
                        }
                    } else {
                        println!("  {}", st.fg(RED, "Неверный номер"));
                    }
                } else {
                    println!("  {}", st.fg(RED, "Введите число"));
                }
                let _ = pause();
            }
            "B" | "" => return Ok(()),
            _ => {
                println!("  {}", st.fg(YELLOW, "Введите A, E, F, P, D, C или B"));
                let _ = pause();
            }
        }
    }
}

fn check(root: &Path, options: &Options, settings: &Settings, st: &Style) -> Result<bool, String> {
    let report = preflight(root, options)?;
    println!("\n{}", banner(st));
    println!("{}", status_panel(st, settings, &Probe::Done(&report)));
    if report.ready && report.client_exists && report.resources_prepared {
        println!(
            "  {}\n",
            st.bold(GREEN, "ГОТОВО: файлы найдены, игра не запускалась.")
        );
    } else if report.ready {
        println!(
            "  {}\n",
            st.bold(
                YELLOW,
                "МОЖНО ЗАПУСКАТЬ: недостающее скачается и подготовится при запуске."
            )
        );
    } else {
        println!(
            "  {}\n",
            st.bold(RED, "НЕ ГОТОВО: исправь то, что отмечено выше.")
        );
    }
    Ok(report.ready)
}

fn run() -> Result<bool, String> {
    let options = parse(
        std::env::args_os().skip(1),
        io::stdin().is_terminal() && terminal_output(),
    )?;
    let st = Style {
        color: terminal_output() && std::env::var_os("NO_COLOR").is_none() && enable_vt(),
    };
    if options.version {
        println!("horizon-offline {VERSION}");
        return Ok(true);
    }
    if options.licenses {
        print!("{}", include_str!("../assets/THIRD_PARTY_LICENSES.txt"));
        return Ok(true);
    }
    if options.help {
        println!(
            "HORIZON OFFLINE {VERSION} · by RRM Network\n\n  --rust           Start the native Rust client\n  --plan           Native preflight; no game\n  --check          Check files; no game\n  --menu           Terminal menu (default in a terminal)\n  --updates-check  Check program versions without installing\n  --no-update      Skip automatic updates for this run\n  --profile NAME   Use specific profile\n  --version        Print program version\n  --licenses       Show all license notices\n\nProfiles store nickname, Minecraft folder, and settings.\nOnly the native Rust client is started. Fabric/Java mod JARs are not executed."
        );
        return Ok(true);
    }
    let root = root()?;

    // Load profiles
    let mut profiles = profiles::Profiles::load(&root);

    // Load performance config
    let perf_config = performance::PerformanceConfig::load(&root);

    // Select profile: CLI arg > saved current > default
    let profile_id = options
        .profile
        .as_deref()
        .or_else(|| profiles.get_current().map(|p| p.id.as_str()))
        .unwrap_or("default");

    if !profiles.set_current(profile_id).is_ok() {
        // Profile not found, create it
        let new_profile = profiles::Profile::new(profile_id.into(), profile_id.into());
        profiles.add(new_profile).ok();
        profiles.set_current(profile_id).ok();
    }
    profiles.update_last_used(profile_id);
    let _ = profiles.save(&root);

    // Get current profile data
    let profile = profiles.get_current().cloned().unwrap_or_default();

    if options.updates_check
        && (options.no_update || std::env::var_os("HORIZON_OFFLINE_NO_UPDATE").is_some())
    {
        println!("  Проверка обновлений отключена.");
        return Ok(true);
    }
    let mut updates = Vec::new();
    if !options.no_update
        && !options.check
        && !options.plan
        && std::env::var_os("HORIZON_OFFLINE_NO_UPDATE").is_none()
    {
        if options.menu {
            ui::intro(&st);
        }
        let result = updater::run(&root, !options.updates_check);
        if result.restarted {
            return Ok(true);
        }
        updates = result.messages;
        if options.updates_check {
            for line in updates {
                println!("  {line}");
            }
            return Ok(true);
        }
        if result.connected && standalone(&root).is_some_and(|s| s.installed().is_some()) {
            let current_profile = profiles.get_current().map(|p| p.id.as_str()).unwrap_or("default");
            match install_runtime(&root, current_profile) {
                Ok(outcome) => {
                    if outcome.changed() {
                        let mut settings = Settings::load(&root);
                        settings.launch = None;
                        settings.save(&root)?;
                    }
                    updates.push(outcome.message());
                }
                Err(error) => {
                    updates.push(format!("Клиент Horizon: проверка недоступна · {error}"))
                }
            }
        }
    }
    let recovery_command = standalone(&root)
        .map(|s| s.command())
        .unwrap_or_else(|| Command::new("horizon-launcher.exe"));
    incremental::recover_pending(&recovery_command)?;
    if options.menu {
        return menu(&root, &st, updates, &mut profiles, &perf_config);
    }
    let mut settings = Settings::load(&root);
    // Apply profile data to settings
    settings.name = profile.name;
    settings.minecraft_dir = profile.minecraft_dir;
    let profile_id = profile.id.clone();
    let mut options = options;
    let custom_args = !options.forwarded.is_empty() || options.plan;
    apply_settings(&mut options, &settings);
    if options.check || (options.plan && standalone(&root).is_some()) {
        check(&root, &options, &settings, &st)
    } else {
        start_game(&root, &mut settings, &options, custom_args, &profile_id, &perf_config)
    }
}

const LOG_FILE: &str = "horizon-offline.log";

/// Where a failure goes besides the screen: a log beside the launcher (best effort).
fn log_failure(message: &str) {
    let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    else {
        return;
    };
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if let Ok(mut file) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(LOG_FILE))
    {
        let _ = writeln!(file, "[unix {seconds}] {message}");
    }
}

/// Shows what went wrong and, in a console window opened by double-click, waits so it can be read.
fn fail(message: Option<&str>) {
    if let Some(message) = message {
        eprintln!("\n  Horizon Offline: {message}");
        log_failure(message);
    }
    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        let _ = prompt("\n  Enter — закрыть...");
    }
}

fn main() -> ExitCode {
    let outcome = std::panic::catch_unwind(run).unwrap_or_else(|panic| {
        let text = panic
            .downcast_ref::<&str>()
            .map(ToString::to_string)
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "неизвестная ошибка".into());
        Err(format!("внутренняя ошибка: {text}"))
    });
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            fail(None);
            ExitCode::FAILURE
        }
        Err(e) => {
            fail(Some(&e));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn simulate_update(
        before: &[&str],
        releases: Result<Value, String>,
        after: &[&str],
        install_result: Result<(), String>,
    ) -> (Result<InstallOutcome, String>, Vec<String>, usize) {
        let mut replies = std::collections::VecDeque::from([
            Ok(json!({ "installed": before })),
            releases,
            Ok(json!({ "installed": after })),
        ]);
        let mut queries = 0;
        let mut installs = Vec::new();
        let result = update_client(
            |args| {
                let expected: &[&str] = if queries == 1 {
                    &["versions", "--json"]
                } else {
                    &["versions", "--installed", "--json"]
                };
                assert_eq!(args, expected);
                queries += 1;
                replies.pop_front().unwrap()
            },
            |tag, _| {
                installs.push(tag.into());
                install_result
            },
        );
        (result, installs, queries)
    }

    fn release(tag: &str, installed: bool) -> Value {
        json!({ "tag": tag, "installed": installed, "available_here": true, "prerelease": false })
    }

    #[test]
    fn current_version_is_reported_without_installing_or_invalidating_paths() {
        let (result, installs, queries) = simulate_update(
            &["nightly-current"],
            Ok(json!([release("nightly-current", true)])),
            &[],
            Ok(()),
        );
        let outcome = result.unwrap();
        assert_eq!(
            outcome,
            InstallOutcome::AlreadyCurrent("nightly-current".into())
        );
        assert!(!outcome.changed());
        assert!(outcome.message().contains("Уже обновлено"));
        assert!(installs.is_empty());
        assert_eq!(queries, 2);
    }

    #[test]
    fn first_install_and_update_report_the_exact_checked_version() {
        for before in [vec![], vec!["retired-build"]] {
            let (result, installs, queries) = simulate_update(
                &before,
                Ok(json!([release("nightly-new", false)])),
                &["nightly-new"],
                Ok(()),
            );
            let expected = if before.is_empty() {
                InstallOutcome::Installed("nightly-new".into())
            } else {
                InstallOutcome::Updated("nightly-new".into())
            };
            let outcome = result.unwrap();
            assert_eq!(outcome, expected);
            assert!(outcome.changed());
            assert_eq!(installs, ["nightly-new"]);
            assert_eq!(queries, 3);
        }
    }

    #[test]
    fn updates_follow_the_official_channel_and_platform() {
        let mut archived = release("nightly-archived", false);
        archived["prerelease"] = json!(true);
        let mut unsupported = release("other-platform", false);
        unsupported["available_here"] = json!(false);
        let (result, installs, _) = simulate_update(
            &["v0.2.1"],
            Ok(json!([
                unsupported,
                archived,
                release("nightly-current", false),
                release("v0.2.1", true)
            ])),
            &["nightly-current"],
            Ok(()),
        );
        assert_eq!(
            result.unwrap(),
            InstallOutcome::Updated("nightly-current".into())
        );
        assert_eq!(installs, ["nightly-current"]);
    }

    #[test]
    fn missing_local_version_is_not_reported_as_current() {
        let (result, installs, _) = simulate_update(
            &[],
            Ok(json!([release("nightly-current", true)])),
            &["nightly-current"],
            Ok(()),
        );
        assert_eq!(
            result.unwrap(),
            InstallOutcome::Installed("nightly-current".into())
        );
        assert_eq!(installs, ["nightly-current"]);
    }

    #[test]
    fn network_empty_and_malformed_replies_never_report_success_or_install() {
        for releases in [
            Err("offline".into()),
            Ok(json!([])),
            Ok(json!({})),
            Ok(json!([{"tag": "bad"}])),
        ] {
            let (result, installs, queries) = simulate_update(&["old"], releases, &[], Ok(()));
            assert!(result.is_err());
            assert!(installs.is_empty());
            assert_eq!(queries, 2);
        }
        assert!(installed_tags(json!({})).is_err());
    }

    #[test]
    fn failed_or_unconfirmed_installs_are_errors() {
        let (result, installs, queries) = simulate_update(
            &["old"],
            Ok(json!([release("new", false)])),
            &["new"],
            Err("download failed".into()),
        );
        assert_eq!(result.unwrap_err(), "download failed");
        assert_eq!(installs, ["new"]);
        assert_eq!(queries, 2);
        let (result, _, queries) = simulate_update(
            &["old"],
            Ok(json!([release("new", false)])),
            &["old"],
            Ok(()),
        );
        assert!(result.unwrap_err().contains("не подтверждена"));
        assert_eq!(queries, 3);
    }

    #[cfg(windows)]
    #[test]
    fn official_json_drains_pipes_and_rejects_errors_bad_json_and_timeouts() {
        let query = |script: &str, timeout| {
            official_json(
                Command::new("powershell.exe").args(["-NoProfile", "-Command", script]),
                timeout,
            )
        };
        let timeout = Duration::from_secs(10);
        let large = query("[Console]::Error.Write(('e' * 100000)); [Console]::Write(('x' * 100000 | ConvertTo-Json -Compress))", timeout).unwrap();
        assert_eq!(large.as_str().unwrap().len(), 100000);
        assert!(
            query("[Console]::Error.Write('offline'); exit 7", timeout)
                .unwrap_err()
                .contains("offline")
        );
        assert!(query("[Console]::Write('bad json')", timeout).is_err());
        let started = Instant::now();
        assert!(query("Start-Sleep -Seconds 30", Duration::from_millis(200)).is_err());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn java_routes_are_rejected_before_any_process() {
        for flag in ["--java", "--fabric"] {
            assert!(parse([OsString::from(flag)], false).is_err());
        }
    }

    #[test]
    fn planning_stays_native_and_noninteractive() {
        let p = parse(
            ["--rust", "--plan", "-Name", "Player"].map(OsString::from),
            true,
        )
        .unwrap();
        assert!(p.plan && !p.menu);
        assert_eq!(p.forwarded, ["-Name", "Player"].map(OsString::from));
        let args: Vec<_> = command(Path::new("C:/package"), &p)
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.iter().any(|a| a.ends_with("Start-HorizonFabric.ps1")));
        assert!(!args.iter().any(|a| a.contains("FabricJava")));
    }

    #[test]
    fn menu_is_only_default_for_a_terminal() {
        assert!(parse([], true).unwrap().menu);
        assert!(!parse([], false).unwrap().menu);
    }

    #[test]
    fn nicknames_follow_the_client_rule() {
        for ok in ["Player", "Ab_1", "a".repeat(16).as_str()] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in ["", "ab", "has space", "ник", "x".repeat(17).as_str(), "a-b"] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn logo_letters_have_even_rows() {
        for letter in "HORIZONFL E".chars().filter(|c| *c != ' ') {
            assert!(
                pixel_glyph(letter)
                    .iter()
                    .all(|row| row.len() == 5 && row.bytes().all(|b| b == b'0' || b == b'1'))
            );
        }
        let rows = logo_rows();
        assert_eq!(rows.len(), 6);
        assert!(rows.iter().all(|r| r.chars().count() == 41));
    }

    #[test]
    fn plain_output_has_no_escape_codes_and_keeps_labels() {
        let st = Style { color: false };
        let profiles = profiles::Profiles::default();
        let text = format!("{}{}", banner(&st), menu_text(&st, &Settings::default(), &profiles));
        assert!(!text.contains('\x1b'));
        assert!(text.contains("HORIZON OFFLINE") && text.contains("by RRM Network"));
        assert!(text.contains("[7]") && text.contains("Импортировать настройки Minecraft"));
        assert!(!text.contains("Fabric Java"));
    }

    #[test]
    fn credits_use_white_by_and_violet_rrm_and_long_paths_fit_the_menu() {
        let st = Style { color: true };
        let text = banner(&st);
        assert!(text.contains(&st.fg(WHITE, "by")));
        assert!(text.contains(&st.bold(VIOLET, "RRM Network")));
        assert_eq!(short_path(&"П".repeat(150), 58).chars().count(), 58);
        let profiles = profiles::Profiles::default();
        let plain = format!(
            "{}{}{}",
            banner(&Style { color: false }),
            status_panel(
                &Style { color: false },
                &Settings::default(),
                &Probe::Skipped
            ),
            menu_text(&Style { color: false }, &Settings::default(), &profiles)
        );
        assert!(plain.lines().count() <= 30);
        assert!(plain.lines().all(|line| line.chars().count() <= 78));
    }

    #[test]
    fn saved_settings_are_forwarded_unless_given_explicitly() {
        let settings = Settings {
            name: "Steve_1".into(),
            minecraft_dir: Some("D:/Games/.minecraft".into()),
            launch: None,
        };
        let mut o = parse(["--rust".into()], false).unwrap();
        apply_settings(&mut o, &settings);
        assert_eq!(
            o.forwarded,
            ["-Name", "Steve_1", "-MinecraftDir", "D:/Games/.minecraft"].map(OsString::from)
        );
        let mut o = parse(["--rust", "-name", "Alex"].map(OsString::from), false).unwrap();
        apply_settings(&mut o, &settings);
        assert_eq!(
            o.forwarded
                .iter()
                .filter(|a| a.to_str() == Some("-Name"))
                .count(),
            0
        );
        assert!(has_flag(&o.forwarded, "-name") && o.forwarded.contains(&OsString::from("Alex")));
    }

    #[test]
    fn settings_round_trip_and_bad_files_fall_back() {
        let dir = std::env::temp_dir().join(format!("horizon-rust-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(Settings::load(&dir), Settings::default());
        let saved = Settings {
            name: "Alex_9".into(),
            minecraft_dir: Some("E:/mc".into()),
            launch: Some(Launch {
                client: "c.exe".into(),
                resources: "r".into(),
                home: "h".into(),
            }),
        };
        saved.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir), saved);
        fs::write(dir.join(SETTINGS_FILE), "{ not json").unwrap();
        assert_eq!(Settings::load(&dir), Settings::default());
        fs::write(dir.join(SETTINGS_FILE), r#"{"name":"bad name!"}"#).unwrap();
        assert_eq!(Settings::load(&dir).name, "Player");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn direct_launch_needs_existing_files_and_matches_the_script_environment() {
        let dir = std::env::temp_dir().join(format!("horizon-rust-direct-{}", std::process::id()));
        let resources = dir.join("res");
        fs::create_dir_all(&resources).unwrap();
        fs::write(resources.join("horizon-resources.json"), "{}").unwrap();
        let client = dir.join("horizon-client.exe");
        fs::write(&client, "").unwrap();
        let home = dir.join("home");
        let launch = Launch {
            client: client.to_string_lossy().into_owned(),
            resources: resources.to_string_lossy().into_owned(),
            home: home.to_string_lossy().into_owned(),
        };
        let mut settings = Settings::default();
        assert!(direct_command(&settings).is_none(), "no remembered paths");
        settings.launch = Some(launch.clone());
        let command = direct_command(&settings).expect("files exist");
        let args: Vec<_> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["--resources", &launch.resources, "--name", "Player"]);
        let envs: Vec<_> = command.get_envs().collect();
        assert!(envs.contains(&(OsStr::new("HORIZON_HOME"), Some(OsStr::new(&launch.home)))));
        assert!(envs.contains(&(OsStr::new("HORIZON_SESSION_FILE"), None)));
        fs::remove_file(&client).unwrap();
        assert!(
            direct_command(&settings).is_none(),
            "stale client path falls back to the script"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn official_launcher_is_found_beside_us_or_in_bin() {
        let dir =
            std::env::temp_dir().join(format!("horizon-rust-official-{}", std::process::id()));
        fs::create_dir_all(dir.join("bin")).unwrap();
        assert!(official_launcher(&dir).is_none());
        fs::write(dir.join("bin/horizon-launcher.exe"), "").unwrap();
        assert_eq!(
            official_launcher(&dir),
            Some(dir.join("bin/horizon-launcher.exe"))
        );
        assert!(install_runtime(&dir.join("missing"), "test").is_err());
        fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn folder_of_exes_mode_downloads_prepares_and_launches_offline() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("horizon-rust-folder-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // A stand-in for the original launcher: `install` makes a version folder with a client,
        // `prepare` writes the resources manifest, and both record what they were given.
        let script = format!(
            "#!/bin/sh\necho \"$1 $2 $3 home=$HORIZON_LAUNCHER_HOME game=$HORIZON_HOME noupdate=$HORIZON_LAUNCHER_NO_SELF_UPDATE\" >> '{log}'\nV=\"$HORIZON_LAUNCHER_HOME/versions/nightly-test\"\ncase \"$1\" in\n versions) if [ \"$2\" = --installed ]; then if [ -f \"$V/.installed\" ]; then echo '{{\"installed\":[\"nightly-test\"]}}'; else echo '{{\"installed\":[]}}'; fi; else echo '[{{\"tag\":\"nightly-test\",\"available_here\":true,\"installed\":false,\"prerelease\":false}}]'; fi;;\n install) mkdir -p \"$V\"; printf '#!/bin/sh\\n' > \"$V/{client}\"; chmod +x \"$V/{client}\"; touch \"$V/.installed\";;\n prepare) mkdir -p \"$V/.local/horizon-client/26.3\"; echo '{{}}' > \"$V/.local/horizon-client/26.3/{manifest}\";;\nesac\n",
            log = dir.join("calls.log").display(),
            client = CLIENT_EXE,
            manifest = RESOURCES_MANIFEST,
        );
        let official = dir.join("horizon-launcher.exe");
        fs::write(&official, script).unwrap();
        fs::set_permissions(&official, fs::Permissions::from_mode(0o755)).unwrap();

        let folder = standalone(&dir).expect("no scripts/ and an original launcher: folder mode");
        let before = folder.report();
        assert!(before.ready && !before.client_exists && !before.resources_prepared);

        let settings = Settings {
            minecraft_dir: Some("D:/mc".into()),
            ..Settings::default()
        };
        let launch = folder.ensure(&settings).expect("installs and prepares");
        assert!(launch.client.ends_with(CLIENT_EXE));
        assert!(launch.resources.contains("horizon-client"));
        assert!(launch.home.ends_with("game") && launch.home.contains("Horizon Offline Data"));
        assert!(launch_command(&launch, "Player").is_some());
        let after = folder.report();
        assert!(after.client_exists && after.resources_prepared);

        let calls = fs::read_to_string(dir.join("calls.log")).unwrap();
        assert!(calls.contains("install nightly-test"), "{calls}");
        assert!(calls.contains("prepare --minecraft D:/mc"), "{calls}");
        assert!(
            calls.contains("noupdate=1") && calls.contains("Horizon Offline Data"),
            "{calls}"
        );

        // Second start: nothing is downloaded or prepared again.
        folder.ensure(&settings).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("calls.log"))
                .unwrap()
                .lines()
                .count(),
            5
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_portable_folder_does_not_pick_up_an_unrelated_parent_package() {
        let folder =
            std::env::temp_dir().join(format!("horizon-portable-root-{}", std::process::id()));
        let portable = folder.join("portable");
        fs::create_dir_all(folder.join("scripts")).unwrap();
        fs::create_dir_all(&portable).unwrap();
        fs::write(folder.join(SCRIPT), "fixture").unwrap();
        fs::write(portable.join("horizon-launcher.exe"), "fixture").unwrap();
        let exe = portable.join("horizon-offline.exe");
        assert_eq!(root_for(&exe, false).unwrap(), portable);
        fs::remove_file(portable.join("horizon-launcher.exe")).unwrap();
        assert_eq!(root_for(&exe, false).unwrap(), folder);
        if folder.parent() == Some(std::env::temp_dir().as_path()) {
            fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn script_packages_keep_the_script_mode() {
        let dir = std::env::temp_dir().join(format!("horizon-rust-scripts-{}", std::process::id()));
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("scripts/Start-HorizonFabric.ps1"), "").unwrap();
        fs::write(dir.join("horizon-launcher.exe"), "").unwrap();
        assert!(standalone(&dir).is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn only_a_fully_ready_install_is_remembered() {
        let dir =
            std::env::temp_dir().join(format!("horizon-rust-remember-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut settings = Settings::default();
        let mut report = Report {
            ready: true,
            client_exists: true,
            resources_prepared: true,
            client: "c.exe".into(),
            resources: "r".into(),
            home: "h".into(),
            problems: vec![],
        };
        remember(&mut settings, &dir, &report);
        assert!(settings.launch.is_some());
        assert_eq!(Settings::load(&dir).launch, settings.launch);
        report.resources_prepared = false;
        remember(&mut settings, &dir, &report);
        assert!(settings.launch.is_none());
        assert!(Settings::load(&dir).launch.is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn status_panel_reports_each_state() {
        let st = Style { color: false };
        let s = Settings::default();
        let mut r = Report {
            ready: true,
            client_exists: true,
            resources_prepared: false,
            client: "c.exe".into(),
            resources: "r".into(),
            home: "H:/home".into(),
            problems: vec!["нет Java".into()],
        };
        let text = status_panel(&st, &s, &Probe::Done(&r));
        assert!(
            text.contains("подготовятся") && text.contains("нет Java") && text.contains("H:/home")
        );
        r.resources_prepared = true;
        assert!(status_panel(&st, &s, &Probe::Done(&r)).contains("готовы"));
        r.ready = false;
        r.client_exists = false;
        assert!(status_panel(&st, &s, &Probe::Done(&r)).contains("не найден"));
        assert!(status_panel(&st, &s, &Probe::Failed("boom\nmore")).contains("boom"));
    }
}
