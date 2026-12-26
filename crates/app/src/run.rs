// SPDX-License-Identifier: GPL-3.0-or-later

//! Composition root: the only place that creates and connects the modules.
//!
//! Startup order: arguments, logging, banner, data directory, configuration (tasks 017 and 027;
//! an invalid file is recovered by task 029),
//! platform detection and performance profile (task 153), runtime sized by the profile, services,
//! ready, wait for shutdown. Shutdown stops the services in the reverse order.

use std::ffi::OsString;
use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use swr_api::{ApiContext, ApiServer, ConfigServices, EmbeddedAssets, ListenPlan, SystemStatus};
use swr_config::{
    CommandLine, ConfigError, ConfigManager, ConfigStore, Environment, LoadInput, Loaded, LogLevel,
    Note, Origin, Outcome, SCHEMA_VERSION, Severity, Validator,
};
use swr_core::{
    EventBus, Parameter, Platform, Service, ShutdownSignal, StorageThresholdCrossed, ThreadManager,
};
use swr_device::{
    ConfigDeviceStore, ConnectionManager, ConnectionService, ConnectionSettings, DeviceManager,
    DiscoveryService, DiscoverySettings, SystemClock,
};
use swr_logging::LogSettings;
use swr_monitor::{
    Category, GeneralFacts, GeneralSource, METRICS_DIR, MetricsHistory, MetricsHistoryService,
    MetricsSettings, Monitor, MonitorService, MonitorSettings, StorageCategory,
};
use swr_satellite::{Catalog, SatelliteManager};

use crate::args::{self, Command, Options, USAGE};
use crate::datadir::{self, Paths};
use crate::exit::ExitStatus;
use crate::instances::AutostartService;
use crate::lifecycle::{Lifecycle, StopOutcome};
use crate::modules;
use crate::recording::RecordingService;
use crate::signals::Terminator;
use crate::spectrum::SpectrumService;
use crate::storage_log::StorageLog;
use crate::thread_log::ThreadLog;

/// Directory of the log files, inside the data directory.
const LOG_DIR: &str = "logs";
/// Maximum time to write the pending log entries at the end.
const LOG_FLUSH_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum time to stop all services after a termination signal.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum time to wind the runtime down after the services stopped.
const RUNTIME_GRACE: Duration = Duration::from_secs(1);

/// Runs the process for the given arguments (without the program name).
pub fn run<I>(args: I) -> ExitStatus
where
    I: IntoIterator<Item = OsString>,
{
    match args::parse(args) {
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "error: {error}\n\n{USAGE}");
            ExitStatus::Usage
        }
        Ok(Command::Version) => {
            let _ = writeln!(
                std::io::stdout(),
                "{} {}",
                swr_core::APP_NAME,
                crate::version::BUILD
            );
            ExitStatus::Success
        }
        Ok(Command::Help) => {
            let _ = writeln!(std::io::stdout(), "{USAGE}");
            ExitStatus::Success
        }
        Ok(Command::Check(options)) => {
            let (cli, env) = sources(&options);
            crate::check::run(&cli, &env, &modules::config_validator())
        }
        // Files of the data directory made by root would be closed to the service account.
        Ok(Command::Run(_) | Command::CreateAdmin { .. }) if crate::account::is_root() => {
            let _ = writeln!(std::io::stderr(), "error: {}", crate::account::REFUSAL);
            ExitStatus::Startup
        }
        Ok(Command::Run(options)) => serve(&options),
        #[cfg(windows)]
        Ok(Command::Service(options)) => crate::service::run(options),
        Ok(Command::CreateAdmin { options, user }) => create_admin(&options, &user),
    }
}

/// Where the settings come from besides the file: the command line and the environment.
fn sources(options: &Options) -> (CommandLine, Environment) {
    let cli = CommandLine {
        data_dir: options.data_dir.clone(),
        config: options.config.clone(),
    };
    let env = Environment::from_pairs(
        std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))),
    );
    (cli, env)
}

/// `create-admin` (task 116): creates an enabled administrator in the credential store of the
/// configured data directory, the password read from standard input. The only way to create the
/// first administrator before the first-access flow of task 173. The account is recorded in the
/// Security log of the data directory; the password never appears anywhere.
fn create_admin(options: &Options, user: &str) -> ExitStatus {
    let (cli, env) = sources(options);
    let validator = modules::config_validator();
    let configured = match load_configuration(&cli, &env, &validator) {
        Ok(configured) => configured,
        Err(failure) => return failure,
    };
    let data_dir = match datadir::absolute(&configured.loaded.settings.general.data_dir) {
        Ok(path) => path,
        Err(error) => {
            return startup_failure(&format!("cannot resolve the data directory: {error}"));
        }
    };
    if let Err(error) = datadir::prepare(&data_dir) {
        return startup_failure(&format!("data directory is not usable: {error}"));
    }
    let logging = swr_logging::init(LogSettings {
        level: tracing_level(configured.loaded.settings.general.log_level),
        console: false,
        directory: Some(data_dir.join(LOG_DIR)),
        ..LogSettings::default()
    });
    let configuration = ConfigManager::new(configured.loaded.settings.clone(), EventBus::new());
    let mut input = std::io::stdin().lock();
    let status = match crate::auth::create_admin(&configuration, &data_dir, user, &mut input) {
        Ok(()) => {
            swr_logging::security!(
                info,
                user,
                role = "admin",
                origin = "command line",
                "administrator account created"
            );
            let _ = writeln!(
                std::io::stdout(),
                "administrator `{user}` created; start the server (or restart it) for authentication to take effect"
            );
            ExitStatus::Success
        }
        Err(error) => {
            swr_logging::security!(
                warn,
                origin = "command line",
                "administrator account not created: {error}"
            );
            let _ = writeln!(std::io::stderr(), "error: {error}");
            ExitStatus::Usage
        }
    };
    if let Ok(handle) = logging
        && !handle.shutdown(LOG_FLUSH_TIMEOUT)
    {
        let _ = writeln!(std::io::stderr(), "error: log writer did not stop in time");
    }
    status
}

#[allow(clippy::too_many_lines)] // the startup sequence of the station, step after step
pub(crate) fn serve(options: &Options) -> ExitStatus {
    let (cli, env) = sources(options);
    // The validation gate of the whole run: the file at startup, then every later change.
    let validator = modules::config_validator();
    let configured = match load_configuration(&cli, &env, &validator) {
        Ok(configured) => configured,
        Err(failure) => return failure,
    };
    let data_dir = match datadir::absolute(&configured.loaded.settings.general.data_dir) {
        Ok(path) => path,
        Err(error) => {
            return startup_failure(&format!("cannot resolve the data directory: {error}"));
        }
    };
    let Configured {
        loaded,
        config,
        store,
        outcome,
        notes: open_notes,
    } = configured;
    if let Some(message) = crate::downgrade::databases(&loaded.settings.database, &data_dir) {
        return crate::downgrade::refuse(&message);
    }
    if let Err(error) = datadir::prepare(&data_dir) {
        return startup_failure(&format!("data directory is not usable: {error}"));
    }
    // The run marker (task 158): taken before anything else writes to the data directory, held
    // for the whole run and removed as the last step of the clean shutdown.
    let swr_storage::recovery::Acquired { marker, previous } =
        match crate::recovery::take_marker(&data_dir, SystemTime::now()) {
            Ok(acquired) => acquired,
            Err(error) => return startup_failure(&error.to_string()),
        };
    let settings = LogSettings {
        level: tracing_level(loaded.settings.general.log_level),
        directory: Some(data_dir.join(LOG_DIR)),
        ..LogSettings::default()
    };
    let logging = match swr_logging::init(settings) {
        Ok(handle) => handle,
        Err(error) => {
            let _ = writeln!(
                std::io::stderr(),
                "error: cannot initialize logging: {error}"
            );
            let _ = marker.release();
            return ExitStatus::Fatal;
        }
    };
    report_open(&outcome, &open_notes, &store);
    let startup = crate::recovery::detect(
        previous,
        &data_dir,
        &loaded.settings.general,
        &outcome,
        SystemTime::now(),
    );
    // The effective document goes through the same validation gate as every later change,
    // with the data directory resolved: a rejected document ends the run before anything starts.
    let mut loaded = loaded;
    loaded.settings.general.data_dir.clone_from(&data_dir);
    match validator.validate_settings(&loaded.settings) {
        Ok(valid) => {
            for warning in &valid.warnings {
                swr_logging::system!(warn, path = %warning.path, code = warning.code, "configuration warning: {}", warning.message());
            }
            loaded.settings = valid.settings;
        }
        Err(error) => {
            let status = reject_configuration(&error);
            release_marker(marker);
            if !logging.shutdown(LOG_FLUSH_TIMEOUT) {
                let _ = writeln!(std::io::stderr(), "error: log writer did not stop in time");
            }
            return status;
        }
    }
    let products_dir = loaded.settings.storage.resolved_products_dir(&data_dir);
    let paths = Paths {
        data_dir,
        config,
        products_dir,
    };
    report_configuration(&loaded);
    // The current document for the whole run; consumers receive snapshots of it and subscribe
    // to its change events (the configuration screen of task 034 applies new documents, which
    // the store writes atomically, and shows the recovery records).
    let configuration = Arc::new(ConfigManager::with_store(
        loaded.settings.clone(),
        EventBus::new(),
        validator,
        store,
    ));
    swr_logging::system!(
        info,
        schema_version = SCHEMA_VERSION,
        revision = %configuration.snapshot().revision(),
        "configuration ready"
    );
    // Detected once; the profile is immutable for the whole run (an override change needs a
    // restart). Detection never fails: unknown values and the fallback profile are reported.
    let platform = Platform::detect(
        &paths.data_dir,
        &configuration.startup().processing.profile_overrides,
    );
    report_platform(&platform);
    crate::file_audit::report(
        &paths,
        &swr_storage::db::database_files(&configuration.startup().database, &paths.data_dir),
    );
    let status = start(&paths, platform, &configuration, logging.buffer(), startup);
    // The process reached the end of its shutdown sequence: the next start is a clean one.
    release_marker(marker);
    if !logging.shutdown(LOG_FLUSH_TIMEOUT) {
        let _ = writeln!(std::io::stderr(), "error: log writer did not stop in time");
    }
    status
}

/// Removes the run marker at the end of an orderly stop; a failure is logged and the next start
/// reports an unexpected shutdown.
fn release_marker(marker: swr_storage::recovery::RunMarker) {
    if let Err(error) = marker.release() {
        swr_logging::system!(warn, %error, "the run marker cannot be removed");
    }
}

/// The configuration read at startup.
struct Configured {
    /// Effective settings, with the overrides.
    loaded: Loaded,
    /// Absolute path of the file.
    config: std::path::PathBuf,
    /// Owner of the file for the rest of the run.
    store: ConfigStore,
    /// How the file was found.
    outcome: Outcome,
    /// Notes of the opening, logged once logging exists.
    notes: Vec<Note>,
}

/// Opens the configuration file (an invalid file is preserved and replaced by the previous good
/// copy or the defaults, task 029), then applies the overrides. A failure prints the message and
/// returns the configuration exit status: an unreadable file, or an invalid override.
fn load_configuration(
    cli: &CommandLine,
    env: &Environment,
    validator: &Validator,
) -> Result<Configured, ExitStatus> {
    let fail = |message: &str| {
        let _ = writeln!(std::io::stderr(), "error: {message}");
        ExitStatus::Config
    };
    let location = swr_config::locate(cli, env);
    let config = datadir::absolute(&location.config)
        .map_err(|e| fail(&format!("cannot resolve the configuration path: {e}")))?;
    let default_data_dir = datadir::absolute(&location.data_dir)
        .map_err(|e| fail(&format!("cannot resolve the data directory: {e}")))?;
    // Read before it is opened: opening replaces a file it cannot use (task 029), which must not
    // happen to the settings of a newer version.
    if let Ok(text) = std::fs::read_to_string(&config)
        && let Err(error) = swr_config::load(&LoadInput {
            file: Some(&text),
            path: &config,
            cli,
            env,
        })
        && let Some(message) = crate::downgrade::configuration(&error)
    {
        return Err(crate::downgrade::refuse(&message));
    }
    let opened = swr_config::open(&config, &default_data_dir, validator)
        .map_err(|e| fail(&e.to_string()))?;
    if let Outcome::Recovered(record) = &opened.outcome {
        // Logging does not exist yet: the operator also sees it on the console.
        let _ = writeln!(std::io::stderr(), "warning: {}", record.summary());
    }
    let loaded = swr_config::load(&LoadInput {
        file: opened.text.as_deref(),
        path: &config,
        cli,
        env,
    })
    .map_err(|e| fail(&e.to_string()))?;
    Ok(Configured {
        loaded,
        config,
        store: opened.store,
        outcome: opened.outcome,
        notes: opened.notes,
    })
}

/// Logs how the configuration file was found: the notes of the opening, and the recovery with
/// the `Warning` state of the module while it is not acknowledged.
fn report_open(outcome: &Outcome, notes: &[Note], store: &ConfigStore) {
    for note in notes {
        match note.severity {
            Severity::Info => swr_logging::system!(info, "{}", note.message),
            Severity::Warning => swr_logging::system!(warn, "{}", note.message),
        }
    }
    if let Outcome::Recovered(record) = outcome {
        swr_logging::system!(
            warn,
            found = record.found.name(),
            used = record.used.name(),
            preserved = record.preserved_file.as_deref().unwrap_or("none"),
            errors = record.errors.len(),
            "configuration recovered from an invalid file"
        );
    }
    let state = store.state();
    if let swr_core::StandardState::Warning(reason) = &state {
        swr_logging::system!(
            warn,
            module = "swr-config",
            state = state.name(),
            code = reason.code(),
            pending = store.recovery_records().len(),
            "configuration recovery not acknowledged: {}",
            reason.message()
        );
    }
}

fn tracing_level(level: LogLevel) -> tracing::Level {
    match level {
        LogLevel::Error => tracing::Level::ERROR,
        LogLevel::Warning => tracing::Level::WARN,
        LogLevel::Information => tracing::Level::INFO,
        LogLevel::Debug => tracing::Level::DEBUG,
        LogLevel::Trace => tracing::Level::TRACE,
    }
}

/// The items of a list setting, separated by commas, for the log.
fn join<T: ToString>(items: &[T]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// Logs the notes of the loader and the effective settings with the origin of each value.
fn report_configuration(loaded: &Loaded) {
    for note in &loaded.notes {
        match note.severity {
            Severity::Info => swr_logging::system!(info, "{}", note.message),
            Severity::Warning => swr_logging::system!(warn, "{}", note.message),
        }
    }
    let settings = &loaded.settings;
    let values = [
        (
            "general.dataDir",
            settings.general.data_dir.display().to_string(),
        ),
        (
            "general.logLevel",
            settings.general.log_level.name().to_owned(),
        ),
        (
            "network.listenAddress",
            settings.network.listen_address.to_string(),
        ),
        ("network.port", settings.network.port.to_string()),
        (
            "network.allowedHosts",
            join(&settings.network.allowed_hosts),
        ),
        (
            "processing.profileOverrides",
            settings
                .processing
                .profile_overrides
                .iter()
                .map(|(parameter, value)| match parameter.kind() {
                    swr_core::ParameterKind::Flag => format!("{}={}", parameter.key(), value != 0),
                    swr_core::ParameterKind::Number => format!("{}={value}", parameter.key()),
                })
                .collect::<Vec<_>>()
                .join(","),
        ),
    ];
    for (key, value) in values {
        let origin = loaded.origin(key).map_or("unknown", Origin::name);
        swr_logging::system!(info, key, value, origin, "effective setting");
    }
}

/// Logs the detected platform, the selected profile and every parameter value with its source.
fn report_platform(platform: &Platform) {
    let description = platform.description();
    let unknown = || "unknown".to_owned();
    swr_logging::system!(
        info,
        family = description.family().name(),
        arch = description.info().architecture(),
        model = description.info().hardware_model().unwrap_or("unknown"),
        board = description.board().name(),
        logical_cores = description
            .logical_cores()
            .map_or_else(unknown, |n| n.to_string()),
        physical_cores = description
            .physical_cores()
            .map_or_else(unknown, |n| n.to_string()),
        memory_bytes = description
            .total_memory_bytes()
            .map_or_else(unknown, |n| n.to_string()),
        simd = description.simd().names().join(","),
        data_storage = description.storage().name(),
        "platform detected"
    );
    let profile = platform.profile();
    if profile.is_fallback() {
        swr_logging::system!(
            warn,
            profile = profile.id().name(),
            reason = profile.reason().name(),
            "platform not identified: using the conservative fallback profile"
        );
    } else {
        swr_logging::system!(
            info,
            profile = profile.id().name(),
            reason = profile.reason().name(),
            "performance profile selected"
        );
    }
    for parameter in Parameter::ALL {
        let source = if profile.is_overridden(*parameter) {
            "override"
        } else {
            "profile"
        };
        swr_logging::system!(
            debug,
            key = parameter.key(),
            value = profile.value(*parameter),
            unit = parameter.unit(),
            source,
            "profile value"
        );
    }
    for (parameter, value) in profile.overrides().iter() {
        swr_logging::system!(
            info,
            key = parameter.key(),
            value,
            profile_value = profile.profile_value(parameter),
            "profile value overridden"
        );
    }
}

/// The effective configuration broke a validation rule: log and print every error and end with
/// the configuration exit status.
fn reject_configuration(error: &ConfigError) -> ExitStatus {
    let Some(report) = error.report() else {
        let _ = writeln!(std::io::stderr(), "error: {error}");
        return ExitStatus::Config;
    };
    for issue in report.errors() {
        let params = issue.params_text();
        swr_logging::system!(error, path = %issue.path, code = issue.code, %params, "configuration rejected: {}", issue.message());
        let _ = writeln!(
            std::io::stderr(),
            "error: configuration `{}`: {} ({}) {params}",
            issue.path,
            issue.message(),
            issue.code
        );
    }
    ExitStatus::Config
}

/// Failure before logging exists: the message goes to standard error.
fn startup_failure(message: &str) -> ExitStatus {
    let _ = writeln!(std::io::stderr(), "error: {message}");
    ExitStatus::Startup
}

fn start(
    paths: &Paths,
    platform: Platform,
    configuration: &Arc<ConfigManager>,
    logs: Arc<swr_logging::RecentBuffer>,
    startup: crate::recovery::Startup,
) -> ExitStatus {
    banner(paths);
    let runtime = match build_runtime(&platform) {
        Ok(runtime) => runtime,
        Err(error) => {
            swr_logging::system!(error, %error, "cannot start the asynchronous runtime");
            return ExitStatus::Startup;
        }
    };
    // The product catalogs of the plugins (task 218): a shipped file that does not parse is a
    // defect of the build, so the application does not start.
    let catalogs = match crate::plugins::catalogs() {
        Ok(catalogs) => Arc::new(catalogs),
        Err(reasons) => {
            swr_logging::system!(
                error,
                reasons = reasons.join("; ").as_str(),
                "a product catalog is not valid"
            );
            return ExitStatus::Startup;
        }
    };
    // The listening plan and, with `network.https`, the certificate (task 124). HTTPS that cannot
    // be served stops the start: the station never falls back to plain HTTP.
    let plan = match listen_plan(paths, configuration) {
        Ok(plan) => plan,
        Err(error) => {
            swr_logging::system!(error, %error, "HTTPS is configured but cannot be started");
            return ExitStatus::Startup;
        }
    };
    let services = services(
        paths,
        platform,
        configuration,
        catalogs,
        plan,
        runtime.handle(),
        logs,
        startup,
    );
    let status = runtime.block_on(supervise(services));
    runtime.shutdown_timeout(RUNTIME_GRACE);
    status
}

/// The listening plan of `network`; with HTTPS, the operator's certificate or the generated one
/// kept in `<dataDir>/tls` (task 124).
fn listen_plan(
    paths: &Paths,
    configuration: &Arc<ConfigManager>,
) -> Result<ListenPlan, swr_api::TlsError> {
    let network = &configuration.startup().network;
    let mut plan = swr_api::plan(network);
    plan.prepare_tls(
        &paths.data_dir.join("tls"),
        swr_api::default_names(network.listen_address, &network.allowed_hosts),
    )?;
    if let Err(error) = plan.prepare_phone_tls(
        &paths.data_dir.join("tls"),
        swr_api::default_names(network.listen_address, &network.allowed_hosts),
    ) {
        swr_logging::network!(
            warn,
            %error,
            "no HTTPS address for a phone: its certificate was not prepared"
        );
    }
    Ok(plan)
}

fn banner(paths: &Paths) {
    swr_logging::system!(info,
        name = swr_core::APP_NAME,
        version = swr_core::APP_VERSION,
        build = crate::version::BUILD.build(),
        revision = crate::version::BUILD.revision(),
        build_kind = crate::version::BUILD.kind().name(),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        pid = std::process::id(),
        config = %paths.config.display(),
        data_dir = %paths.data_dir.display(),
        "starting"
    );
    if let Some(warning) = unoptimized_build_warning(OPTIMIZED_BUILD) {
        swr_logging::system!(warn, profile = "dev", "{warning}");
    }
    for module in modules::descriptors() {
        swr_logging::system!(
            info,
            module = module.id(),
            layer = module.layer(),
            state = module.state().name(),
            "module"
        );
    }
}

/// Whether this binary was built with the release profile (the `dev` profile keeps debug
/// assertions on and optimizations off, `docs/development/build.md#profiles`).
const OPTIMIZED_BUILD: bool = !cfg!(debug_assertions);

/// The startup warning of a build without optimizations: its demodulator runs several times
/// slower than real time on a Raspberry Pi, so a live reception loses samples
/// (`docs/development/build.md#profiles`).
fn unoptimized_build_warning(optimized: bool) -> Option<&'static str> {
    (!optimized).then_some(
        "this is a development build without optimizations: live reception can lose samples; \
         build with the release profile (./run.sh run --release) to receive",
    )
}

/// Worker threads and blocking pool limit of the runtime, from the profile
/// (`docs/architecture/threading.md`).
fn runtime_threads(platform: &Platform) -> (usize, usize) {
    let profile = platform.profile();
    (
        profile.count(Parameter::RuntimeWorkerThreads),
        profile.count(Parameter::RuntimeBlockingThreads),
    )
}

fn build_runtime(platform: &Platform) -> std::io::Result<tokio::runtime::Runtime> {
    let (workers, blocking) = runtime_threads(platform);
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .max_blocking_threads(blocking)
        .thread_name("swr-tokio")
        .enable_io()
        .enable_time()
        .build()
}

/// Services in startup order. Each module task adds its service here.
#[allow(clippy::too_many_lines, clippy::too_many_arguments)] // the composition root lists every service in start order
fn services(
    paths: &Paths,
    platform: Platform,
    configuration: &Arc<ConfigManager>,
    catalogs: Arc<swr_image::CatalogSet>,
    plan: ListenPlan,
    runtime: &tokio::runtime::Handle,
    logs: Arc<swr_logging::RecentBuffer>,
    startup: crate::recovery::Startup,
) -> Vec<Box<dyn Service>> {
    let now = SystemTime::now();
    // The state of the listen plan is set once the authentication-active predicate is read.
    let status = SystemStatus::new(swr_core::StandardState::Running, now);
    let storage_events = EventBus::new();
    let storage_log = StorageLog::new(storage_events.subscribe(STORAGE_EVENT_QUEUE));
    let monitor = build_monitor(&platform, &status, paths, storage_events.clone());
    // The IQ file source plays the recordings and the playback directory (task 065).
    crate::recording::configure_playback(
        &paths.data_dir,
        &configuration.startup().sdr.playback_files,
    );
    // Device events have no subscriber until the Web API exposes them (task 159); the bus then
    // costs nothing per event.
    let devices = DeviceManager::with_registry(
        DiscoverySettings::from_config(&configuration.startup().sdr),
        EventBus::new(),
    );
    // Remote SDR sources (task 280): listed from the configuration at each scan.
    crate::remote_sources::configure(&devices, configuration);
    // Connection events and snapshots have no subscriber until the Web API exposes them (task
    // 159); state changes reach the log. Stopped before discovery (reverse order), so every
    // device is released while the list still exists.
    // The dedicated threads (acquisition first, task 056) are created through one manager whose
    // events reach the log; the acquisition blocks and pool are sized by the profile.
    let threads = ThreadManager::new();
    // The database (task 154): opened before the services that will record in it; a store that
    // cannot be used is reported with its state and never stops reception.
    let (database, database_events) =
        crate::database::open(configuration, &paths.data_dir, platform.profile(), &threads);
    if let Err(error) = monitor.register(Box::new(crate::database::DatabaseSource::new(
        database.clone(),
    ))) {
        swr_logging::system!(warn, "the database is not monitored: {error}");
    }
    // Recovery after an unexpected shutdown (task 158): the database and the incomplete files are
    // verified here, before any module that uses them is built; the states are resumed by the
    // recovery service once the others have started.
    let recovery = crate::recovery::verify(
        startup,
        &database,
        runtime,
        &crate::recovery::file_participants(&paths.data_dir, &paths.products_dir, &database),
    );
    let open_recovery_reports = crate::recovery::open_reports(&database);
    let recovery_reports = swr_api::RecoveryServices::new(Some(database.clone()));
    let recording_threads = threads.clone();
    let spectrum_threads = threads.clone();
    let pipeline_threads = threads.clone();
    let product_threads = threads.clone();
    let orbital_threads = threads.clone();
    let thread_log = ThreadLog::new(
        threads.events(THREAD_EVENT_QUEUE),
        monitor.level_changes(THREAD_EVENT_QUEUE),
    );
    // Authentication (task 116): the credential store and the service over it. The predicate
    // decides the listen address: a non-loopback address only with an enabled administrator.
    let (credentials, credential_events) =
        crate::auth::open(configuration, &paths.data_dir, &threads);
    let crate::auth::Accounts {
        auth,
        known: accounts_known,
    } = crate::auth::start(
        &credentials,
        &threads,
        runtime,
        &configuration.startup().database,
        &paths.data_dir,
        swr_auth::SessionPolicy::from_config(&configuration.startup().security),
    );
    let alert_secrets = swr_auth::SecretStore::new(credentials.clone());
    let connections = ConnectionManager::with_threads(
        devices.clone(),
        ConnectionSettings::from_config(&configuration.startup().sdr)
            .with_profile(platform.profile()),
        Some(Arc::new(ConfigDeviceStore::new(Arc::clone(configuration)))),
        Arc::new(SystemClock::new()),
        threads,
    );
    // Backpressure (task 059): the devices measure the fill of the processing queues into the
    // monitor's load signal, and thin out the taps by the monitor's degradation level.
    connections.bind_load(monitor.processing_load(), monitor.degradation_state());
    // IQ recording (task 064): a recording subscription per recorded device, sized like the
    // processing queue; stopped before the devices are released (reverse order).
    let recordings = crate::recording::recordings(
        &paths.data_dir,
        &connections,
        platform.profile().count(Parameter::ProcessingQueueCapacity),
        recording_threads,
    );
    // Spectrum (task 048): a tap per watched device, started by the first client of the
    // `spectrum.frames` channel and stopped with the last; stopped before the devices are released.
    let spectrum = crate::spectrum::spectrum(
        &connections,
        swr_dsp::fft::FftLimits::from_profile(platform.profile()),
        spectrum_threads,
    );
    // Processing metrics of the reception path (task 066), read on the monitoring side.
    if let Err(error) = monitor.register(Box::new(crate::reception_metrics::ReceptionSource::new(
        connections.clone(),
        recordings.clone(),
    ))) {
        swr_logging::system!(warn, "the reception metrics are not monitored: {error}");
    }
    // Pipelines (task 070): each fed by a processing subscription of its device; stopped after
    // the devices (reverse order), so their sources have closed and they drain.
    let pipelines = crate::pipelines::registry(
        &connections,
        platform.profile(),
        pipeline_threads,
        monitor.degradation_state(),
    );
    // Pipeline metrics (task 073): the latest snapshot of each pipeline, read on the monitoring
    // side.
    if let Err(error) = monitor.register(Box::new(crate::pipeline_metrics::PipelineSource::new(
        pipelines.clone(),
    ))) {
        swr_logging::system!(warn, "the pipeline metrics are not monitored: {error}");
    }
    let satellites = satellite_manager();
    // Plugins, product storage and the pipeline instances (tasks 164, 168 and 074).
    let links = Arc::new(crate::products::ReceptionLinks::new());
    let (plugins, products, instances, constellation, meteor_reports, bulletins) = reception(
        paths,
        &platform,
        &pipelines,
        &connections,
        configuration,
        &monitor,
        &product_threads,
        &satellites,
        &database,
        &links,
    );
    // The SNR of the running reception (task 424), measured in the spectrum now and then.
    let snr = Arc::new(crate::snr::Latest::default());
    if let Err(error) = monitor.register(Box::new(crate::snr::SnrSource::new(Arc::clone(&snr)))) {
        swr_logging::system!(warn, "the SNR is not monitored: {error}");
    }
    let snr_service = crate::snr::SnrService::new(
        crate::snr::probe(
            connections.clone(),
            instances.clone(),
            Arc::clone(&plugins),
            Arc::clone(&satellites),
            Arc::clone(configuration),
            swr_dsp::fft::FftLimits::from_profile(platform.profile()),
        ),
        snr,
        &product_threads,
    );
    // The signal chain (task 413): derived from the counters of the pipelines, read by the API
    // and recorded as measurements.
    let chain = Arc::new(crate::chain::ChainService::new(
        pipelines.clone(),
        instances.clone(),
    ));
    if let Err(error) = monitor.register(Box::new(crate::chain::ChainMeasurements::new(
        Arc::clone(&chain),
    ))) {
        swr_logging::system!(warn, "the signal chain is not monitored: {error}");
    }
    // The pass gate (task 303): starts and stops the gated instances with the predicted passes;
    // the recorder reads the pass of each gated reception from its board.
    let pass_board = crate::pass_gate::PassBoard::default();
    let pass_gate = crate::pass_gate::PassGateService::new(
        crate::pass_gate::PassGate::new(
            crate::pass_gate::OrbitalPlanner::new(
                Arc::clone(&satellites),
                Arc::clone(configuration),
                database.clone(),
            ),
            crate::pass_gate::ManagedInstances::new(instances.clone(), Arc::clone(configuration))
                .with_recorder(Arc::new(recordings.clone())),
            pass_board.clone(),
        ),
        product_threads.clone(),
    );
    // The reception history (task 170): records each run of an instance in the database.
    let reception_events = EventBus::<swr_storage::receptions::ReceptionEvent>::new();
    let reception_recorder = crate::reception_history::ReceptionRecorderService::new(
        database.clone(),
        &instances,
        &connections,
        Arc::new(
            crate::reception_history::AppObserver::new(
                instances.clone(),
                pipelines.clone(),
                connections.clone(),
                Arc::clone(&plugins),
                Arc::clone(&satellites),
                Arc::clone(configuration),
                Arc::clone(&constellation),
            )
            .with_passes(Arc::new(move |instance: &str| pass_board.get(instance)))
            .with_meteor_reports(meteor_reports),
        ),
        Arc::clone(&links),
        reception_events.clone(),
        crate::reception_history::checkpoint_interval(platform.profile()),
        &product_threads,
    );
    // The reception quality history (task 226): per-minute aggregates of the reception and
    // pipeline measurements, in memory and written to the data tree with the interval of the
    // metrics history (task 423), outside the reception path on threads of lowered priority.
    let quality_status = Arc::new(crate::quality_history::Status::default());
    if let Err(error) = monitor.register(Box::new(
        crate::quality_history::QualityHistorySource::new(Arc::clone(&quality_status)),
    )) {
        swr_logging::system!(warn, "the quality history is not monitored: {error}");
    }
    let quality_settings: crate::quality_history::SettingsSource = {
        let configuration = Arc::clone(configuration);
        Arc::new(move || {
            let snapshot = configuration.snapshot();
            let monitoring = &snapshot.settings().monitoring;
            let metrics = &monitoring.metrics_history;
            crate::quality_history::RecorderSettings {
                history: monitoring.quality_history.clone(),
                flush_interval: MetricsSettings::new(
                    true,
                    metrics.flush_minutes,
                    metrics.keep_days,
                )
                .flush_interval,
            }
        })
    };
    let quality_store = swr_monitor::QualityStore::new(paths.data_dir.join(METRICS_DIR));
    // The rows that task 226 wrote in the database: served until they expire, never added to.
    let old_rows = database.clone();
    let quality_history = crate::quality_history::QualityHistoryService::new(
        monitor.clone(),
        quality_store.clone(),
        Box::new(move |cutoff| {
            swr_storage::quality::delete_before_blocking(&old_rows, cutoff).unwrap_or(0)
        }),
        quality_settings,
        quality_status,
        &product_threads,
    );
    // The time series of the metrics (task 406): in memory, written to the data tree only after
    // the configured interval and at an orderly shutdown.
    let metrics_settings: swr_monitor::SettingsSource = {
        let configuration = Arc::clone(configuration);
        Arc::new(move || {
            let history = configuration
                .snapshot()
                .settings()
                .monitoring
                .metrics_history
                .clone();
            MetricsSettings::new(history.enabled, history.flush_minutes, history.keep_days)
                .with_series(history.series)
        })
    };
    let metrics_history = MetricsHistory::with_observer(
        paths.data_dir.join(METRICS_DIR),
        metrics_settings,
        swr_monitor::system_clock(),
        Arc::new(log_left_out),
    );
    let recording_service = RecordingService::new(
        recordings.clone(),
        connections.clone(),
        crate::recording::devices_at_startup(&configuration.startup().sdr),
    );
    let mut services: Vec<Box<dyn Service>> = vec![
        // First, so that it stops last, after every service that may record in it.
        Box::new(crate::database::DatabaseService::new(
            database.clone(),
            database_events,
        )),
        // Early, so that it stops after the Web API that uses it.
        Box::new(crate::auth::AuthService::new(
            credentials,
            crate::auth::Accounts {
                auth: auth.clone(),
                known: accounts_known,
            },
            credential_events,
        )),
        Box::new(storage_log),
        Box::new(thread_log),
        Box::new(MonitorService::new(monitor.clone())),
        Box::new(MetricsHistoryService::new(
            metrics_history.clone(),
            monitor.clone(),
        )),
        Box::new(DiscoveryService::new(devices)),
    ];
    // Before the pipelines in the list, so that it stops after them and writes what they
    // delivered (reverse order).
    let storage = products
        .clone()
        .map(|store| (store, paths.data_dir.clone()));
    // The image index (task 088) reads the database and the files of the store: it stops before
    // the store and the database do.
    let mut images = None;
    let mut retention = None;
    let mut removals = None;
    if let Some(store) = products {
        // The products the retention removes (task 171) reach the image index here.
        let removed = EventBus::<swr_storage::ProductRemoved>::new();
        removals = Some(removed.clone());
        images = crate::images::start(
            &database,
            &store,
            paths.data_dir.clone(),
            configuration,
            &removed,
            platform.description().total_memory_bytes(),
            &product_threads,
        );
        retention = crate::retention::start(
            &database,
            &store,
            paths.data_dir.clone(),
            configuration,
            removed,
            &product_threads,
        );
        services.push(Box::new(crate::products::ProductService::new(store)));
    }
    let image_resources = images
        .as_ref()
        .map(|service| (service.index(), database.clone()));
    let product_rules = images
        .as_ref()
        .and_then(crate::images::ImageService::products);
    // The counters of the automatic enhanced products (task 249; task 252 named them).
    if let Some(source) = images
        .as_ref()
        .and_then(crate::images::ImageService::colour_source)
        && let Err(error) = monitor.register(Box::new(source))
    {
        swr_logging::system!(warn, "the colour images are not monitored: {error}");
    }
    if let Some(service) = images {
        services.push(Box::new(service));
    }
    // After the images in the list: it stops first, before the index, the store and the database
    // it uses.
    let retention_resource = retention
        .as_ref()
        .map(crate::retention::RetentionService::retention);
    if let Some(service) = retention {
        services.push(Box::new(service));
    }
    // The search database of the received text, for the text search API (task 378).
    let text_index = bulletins.text_index();
    // The weather bulletin retention (task 212): stops before the database it writes to.
    services.push(Box::new(bulletins));
    // The backups (task 030): after the retention in the list, so they stop before the database.
    let backups = crate::backup::start(
        &database,
        storage.as_ref().map(|(store, _)| store),
        paths.data_dir.clone(),
        configuration,
        &product_threads,
    );
    let backup_resource = backups.as_ref().map(crate::backup::BackupService::backups);
    let backup_events = backups.as_ref().map(crate::backup::BackupService::events);
    if let Some(service) = backups {
        services.push(Box::new(service));
    }
    // After the images and before the pipelines in the list, so that it stops after the pipelines
    // (it records how they ended) and before the database.
    services.push(Box::new(reception_recorder));
    // Next to it: it stops with the pipelines, writes the minute in progress and ends before the
    // database does.
    services.push(Box::new(quality_history));
    services.extend([
        Box::new(crate::pipelines::PipelineService::new(pipelines)) as Box<dyn Service>,
        Box::new(ConnectionService::new(connections.clone())),
        Box::new(recording_service),
        Box::new(SpectrumService::new(spectrum.clone())),
        Box::new(snr_service),
        Box::new(
            AutostartService::new(instances.clone(), configuration)
                .with_read_only_watch(&connections)
                .with_removed_hook(forget_removed_instances(&database)),
        ),
        // After the instances: it stops first, ending the reception it started.
        Box::new(pass_gate),
        // After every module that may restore a state; before the Web API.
        Box::new(crate::recovery::RecoveryService::new(
            recovery,
            open_recovery_reports,
            vec![Arc::new(crate::recovery_pipelines::PipelineStates::new(
                crate::recovery_pipelines::ManagedInstances::new(
                    instances.clone(),
                    Arc::clone(configuration),
                ),
            ))],
            database.clone(),
            recovery_reports.clone(),
            status.clone(),
            runtime.clone(),
        )),
    ]);
    // The alerts (task 313): subscribed here, before any publisher starts; the evaluation stops
    // right after the Web API, and the writer of the history before the database.
    let alerts = {
        let current = instances.clone();
        let station = status.clone();
        let alert_monitor = monitor.clone();
        crate::alerts::AlertService::new(
            crate::alerts::Feeds::subscribe(crate::alerts::Modules {
                configuration,
                connections: &connections,
                transitions: &instances.transitions(),
                pipelines: Box::new(move || {
                    let views = current.views().into_iter();
                    views.map(|view| (view.spec.name, view.state)).collect()
                }),
                station: Box::new(move || station.get().0),
                storage: &storage_events,
                removed: removals.as_ref(),
                receptions: &reception_events,
                security: auth.as_ref().map(swr_auth::Authenticator::security_events),
                backups: backup_events.as_ref(),
                measurements: Box::new(move || crate::alerts::numbers(&alert_monitor.snapshot())),
                load: monitor.degradation_state(),
            }),
            database.clone(),
            alert_secrets,
            swr_alert::delivery::Retry::default(),
            product_threads.clone(),
        )
    };
    if let Err(error) = monitor.register(Box::new(alerts.metrics())) {
        swr_logging::system!(warn, "the alerts are not monitored: {error}");
    }
    let alert_events = alerts.events();
    let alert_delivery = alerts.delivery();
    services.push(Box::new(alerts));
    // The interface preferences of a user who no longer exists (task 407, ADR-044 decision 4).
    if let Some(auth) = auth.clone() {
        crate::preferences_sweep::spawn(runtime, auth, database.clone());
    }
    services.extend(api_server(
        plan,
        platform,
        status,
        now,
        monitor,
        configuration,
        orbital_threads,
        ApiResources {
            logs: (logs, paths.data_dir.join(LOG_DIR)),
            recordings,
            spectrum,
            plugins,
            instances,
            satellites,
            devices: connections,
            constellation,
            chain,
            storage,
            images: image_resources,
            product_rules,
            retention: retention_resource,
            backups: backup_resource,
            recovery: recovery_reports,
            catalogs,
            quality: (database.clone(), quality_store),
            metrics: metrics_history,
            alerts: (database.clone(), alert_events, alert_delivery),
            text_search: text_index.map(|index| (index, database.clone())),
            receptions: (database, reception_events),
            auth,
            accounts_known,
        },
    ));
    services
}

/// The reception side of the composition root: the internal plugins (task 164: registered
/// explicitly, validated at startup), the GOES HRIT stage factories beside the engine catalog
/// with their measurements (task 168), the product store, and the pipeline instances of the
/// configuration (task 074), through which the API and the autostart both go, and the
/// constellation of the demodulator with its MER measurement (task 228).
#[allow(clippy::too_many_arguments)] // the composition root connects the modules here
fn reception(
    paths: &Paths,
    platform: &Platform,
    pipelines: &swr_pipeline::Pipelines,
    connections: &ConnectionManager,
    configuration: &Arc<ConfigManager>,
    monitor: &Monitor,
    threads: &ThreadManager,
    satellites: &Arc<SatelliteManager>,
    database: &swr_storage::db::Database,
    links: &Arc<crate::products::ReceptionLinks>,
) -> (
    Arc<swr_plugin::PluginRegistry>,
    Option<swr_storage::ProductStore>,
    swr_pipeline::InstanceManager,
    Arc<crate::constellation::Constellation>,
    swr_plugin_meteor_lrpt::Reports,
    crate::bulletin_worker::BulletinService,
) {
    let plugins = crate::plugins::registry(pipelines);
    let reports = crate::goes_hrit::reports(platform.profile());
    // The weather bulletin retention (task 212): the EMWIN stage offers its text products to a
    // bounded queue; the worker thread classifies and stores them. It never blocks reception.
    // The search database of the received text (task 376): the worker offers each bulletin to it
    // without waiting; it is written to the disk at an interval, and when the service stops.
    let text_index = crate::text_index::open(configuration, &paths.data_dir, threads);
    if let Some(runtime) = &text_index
        && let Err(error) = monitor.register(Box::new(crate::text_index::TextIndexSource::new(
            runtime.index().clone(),
        )))
    {
        swr_logging::system!(warn, "the text index is not monitored: {error}");
    }
    // The decoded GOES DCS messages enter the same buffer (task 377), through the platform filter.
    crate::text_index::connect_dcs(
        &reports.dcs,
        text_index.as_ref().map(|runtime| runtime.index()),
        configuration,
        &paths.data_dir,
    );
    let (bulletins, bulletin_status) = crate::bulletin_worker::start(
        database,
        paths.data_dir.clone(),
        configuration,
        &reports.bulletins,
        threads,
        text_index,
    );
    if let Err(error) = monitor.register(Box::new(crate::bulletin_worker::BulletinSource::new(
        bulletin_status,
    ))) {
        swr_logging::system!(warn, "the weather bulletins are not monitored: {error}");
    }
    let mut stages = swr_pipeline::StageRegistry::with_catalog();
    crate::goes_hrit::register_stages_with(
        &mut stages,
        &reports,
        &crate::goes_hrit::selection_source(Arc::clone(configuration)),
    );
    let meteor_reports = crate::meteor_lrpt::reports(platform.profile());
    crate::meteor_lrpt::register_stages(&mut stages, &meteor_reports);
    crate::plugins::register_himawaricast_stages(&mut stages);
    let telemetry = Arc::clone(&reports.telemetry);
    if let Err(error) = monitor.register(Box::new(crate::goes_hrit::GoesHritSource::new(
        reports,
        pipelines.clone(),
    ))) {
        swr_logging::system!(warn, "the GOES HRIT metrics are not monitored: {error}");
    }
    // One writer thread behind a queue sized by the profile. Without the store a pipeline that
    // delivers products is refused at its start, with the reason.
    let products = product_store(
        paths,
        platform,
        threads,
        monitor,
        configuration,
        database,
        links,
    );
    let instances = crate::instances::manager(
        Arc::clone(&plugins),
        platform.profile(),
        pipelines.clone(),
        connections,
        configuration,
        crate::instances::Reception {
            stages,
            sinks: products.as_ref().map(|(_, sinks)| Arc::clone(sinks)),
            prepare: Some(crate::tuning::source_preparer(
                connections.clone(),
                Arc::clone(satellites),
                Arc::clone(configuration),
            )),
        },
    );
    let constellation = Arc::new(
        crate::constellation::Constellation::new(telemetry, pipelines.clone(), instances.clone())
            .with_meteor(&meteor_reports),
    );
    if let Err(error) = monitor.register(Box::new(crate::constellation::MerSource::new(
        Arc::clone(&constellation),
    ))) {
        swr_logging::system!(warn, "the modulation error ratio is not monitored: {error}");
    }
    (
        plugins,
        products.map(|(store, _)| store),
        instances,
        constellation,
        meteor_reports,
        bulletins,
    )
}

/// The product store and the sink factory of the pipelines, with the store's measurements
/// registered. `None` when the store cannot start: the failure is logged and the pipelines that
/// deliver products are refused.
fn product_store(
    paths: &Paths,
    platform: &Platform,
    threads: &ThreadManager,
    monitor: &Monitor,
    configuration: &Arc<ConfigManager>,
    database: &swr_storage::db::Database,
    links: &Arc<crate::products::ReceptionLinks>,
) -> Option<(swr_storage::ProductStore, swr_pipeline::SinkFactory)> {
    let capacity = platform.profile().count(Parameter::ProductQueueCapacity);
    // The writes in flight go to `<data>/tmp`, each stored file gets its database reference, and
    // the free space of the volume of the products comes from the system's volume list (the
    // measurement of the storage monitoring, task 033).
    let options = swr_storage::StoreOptions {
        data_dir: Some(paths.data_dir.clone()),
        database: Some(database.clone()),
        free_space: Some(crate::recording::free_space()),
        min_free_bytes: configuration.snapshot().settings().storage.min_free_bytes(),
        ..swr_storage::StoreOptions::new(capacity)
    };
    let store =
        match swr_storage::ProductStore::start_at(paths.products_dir.clone(), options, threads) {
            Ok(store) => store,
            Err(error) => {
                swr_logging::system!(
                    error,
                    code = error.code(),
                    "the product store did not start, products cannot be stored: {error}"
                );
                return None;
            }
        };
    let counters = Arc::new(crate::products::SinkCounters::default());
    if let Err(error) = monitor.register(Box::new(crate::products::ProductSource::new(
        store.clone(),
        Arc::clone(&counters),
    ))) {
        swr_logging::system!(warn, "the product store is not monitored: {error}");
    }
    let sinks = crate::products::sink_factory(
        store.clone(),
        paths.data_dir.clone(),
        Arc::clone(configuration),
        counters,
        Some(Arc::clone(links)),
    );
    Some((store, sinks))
}

/// The services of the reception side the Web API reads.
struct ApiResources {
    /// The recent entries of the logging system and the directory of its files (task 156).
    logs: (Arc<swr_logging::RecentBuffer>, std::path::PathBuf),
    /// The authentication service (task 116); `None` when the credential store is not usable.
    auth: Option<swr_auth::Authenticator>,
    /// Whether the accounts could be read; the API answers nobody otherwise.
    accounts_known: bool,
    /// The product catalogs of the plugins (task 218).
    catalogs: Arc<swr_image::CatalogSet>,
    /// The image index and the database its queries read (task 088).
    images: Option<(swr_image::ImageIndex, swr_storage::db::Database)>,
    /// The runner of the automatic enhanced products (task 249).
    product_rules: Option<swr_image::AutoProducts>,
    /// The retention (task 171).
    retention: Option<swr_storage::retention::Retention>,
    /// The backups (task 030).
    backups: Option<swr_storage::backup::Backups>,
    /// The recovery reports (task 158).
    recovery: swr_api::RecoveryServices,
    /// The IQ recordings (task 064).
    recordings: swr_dsp::recording::Recordings,
    /// The spectrum service (task 048).
    spectrum: swr_dsp::spectrum::Spectrum,
    /// The internal plugins (task 164).
    plugins: Arc<swr_plugin::PluginRegistry>,
    /// The pipeline instances (task 074).
    instances: swr_pipeline::InstanceManager,
    /// The satellite profiles (task 165), shared with the tuning of the receivers.
    satellites: Arc<SatelliteManager>,
    /// The device manager the SDR resources read (task 204).
    devices: ConnectionManager,
    /// The constellation of the running demodulator (task 228).
    constellation: Arc<crate::constellation::Constellation>,
    /// The signal chain of the pipelines (task 413).
    chain: Arc<crate::chain::ChainService>,
    /// The product store (task 087) and the data root the storage status reports.
    storage: Option<(swr_storage::ProductStore, std::path::PathBuf)>,
    /// The database, with the old rows of the reception quality history (task 226), and the
    /// store of its minutes (task 423).
    quality: (swr_storage::db::Database, swr_monitor::QualityStore),
    /// The time series of the metrics (task 406).
    metrics: MetricsHistory,
    /// The alert history and the records of the evaluation (task 315).
    alerts: (
        swr_storage::db::Database,
        EventBus<swr_alert::AlertEvent>,
        crate::alerts::Delivery,
    ),
    /// The search database of the received text and the database of the saved filters of the
    /// text search (task 378); `None` when the text store did not open.
    text_search: Option<(
        swr_storage::text_index::TextIndex,
        swr_storage::db::Database,
    )>,
    /// The database of the reception history and the notices of its recorder (task 170).
    receptions: (
        swr_storage::db::Database,
        EventBus<swr_storage::receptions::ReceptionEvent>,
    ),
}

/// Thread events waiting for the log; they are rare (a refused priority, a failure), and the
/// oldest is dropped when the log cannot keep up.
const THREAD_EVENT_QUEUE: usize = 64;

/// Notifications of the storage monitoring waiting for the log; they are rare (a threshold
/// crossing), and the oldest is dropped when the log cannot keep up.
const STORAGE_EVENT_QUEUE: usize = 16;

/// The data categories that have a configured location today: the whole data directory, the
/// logs, the IQ recordings (task 064) and the products (task 168). The other categories (backups,
/// database) are added by the tasks that give them a directory.
fn storage_categories(paths: &Paths) -> Vec<StorageCategory> {
    vec![
        StorageCategory {
            category: Category::Data,
            path: paths.data_dir.clone(),
        },
        StorageCategory {
            category: Category::Recordings,
            path: crate::recording::directory(&paths.data_dir),
        },
        StorageCategory {
            category: Category::Logs,
            path: paths.data_dir.join(LOG_DIR),
        },
        StorageCategory {
            category: Category::Products,
            path: paths.products_dir.clone(),
        },
    ]
}

/// The monitor with its sources. Modules register their sources here; the monitor and the API
/// know nothing about what a source reads.
fn build_monitor(
    platform: &Platform,
    status: &SystemStatus,
    paths: &Paths,
    storage_events: EventBus<StorageThresholdCrossed>,
) -> Monitor {
    let monitor = Monitor::new(MonitorSettings::from_profile(platform.profile()));
    let info = platform.description().info();
    let state = status.clone();
    let general = GeneralSource::new(
        GeneralFacts {
            os_name: info.os_name().map(str::to_owned),
            os_version: info.os_version().map(str::to_owned),
            hardware_model: info.hardware_model().map(str::to_owned),
            architecture: info.architecture(),
            version: crate::version::BUILD.version(),
        },
        Arc::new(move || state.get().0.name().to_owned()),
        GeneralSource::uptime_since_now(),
    );
    if let Err(error) = monitor.register(Box::new(general)) {
        swr_logging::system!(error, %error, "cannot register the general information source");
    }
    for source in swr_monitor::system_sources(platform.profile()) {
        let id = source.id();
        if let Err(error) = monitor.register(source) {
            swr_logging::system!(error, %error, source = id, "cannot register a measurement source");
        }
    }
    let storage = swr_monitor::storage_source(
        platform.profile(),
        // The volume of the products directory is reported too when it is on another one.
        &[paths.data_dir.clone(), paths.products_dir.clone()],
        storage_categories(paths),
        Some(storage_events),
    );
    if let Some(source) = storage {
        if let Err(error) = monitor.register(source) {
            swr_logging::system!(error, %error, "cannot register the storage source");
        }
    } else {
        swr_logging::system!(
            warn,
            "the storage of the data directory cannot be monitored"
        );
    }
    monitor
}

/// The Web API: last in the order, so that it stops first and no request arrives while the
/// other services stop.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)] // the composition root hands each service its part
fn api_server(
    plan: ListenPlan,
    platform: Platform,
    status: SystemStatus,
    started_at: SystemTime,
    monitor: Monitor,
    configuration: &Arc<ConfigManager>,
    threads: ThreadManager,
    resources: ApiResources,
) -> Vec<Box<dyn Service>> {
    let assets = EmbeddedAssets;
    if assets.is_empty() {
        swr_logging::system!(
            warn,
            "the web interface is not part of this build: only the API is served"
        );
    } else {
        swr_logging::system!(
            info,
            files = assets.len(),
            "web interface embedded in the binary"
        );
    }
    let context = ApiContext::new(
        crate::version::BUILD,
        platform,
        status,
        started_at,
        Arc::new(assets),
        plan.access().clone(),
        EventBus::new(),
    )
    .with_security_limits(&configuration.startup().security)
    .with_time_zone(jiff::tz::TimeZone::system().iana_name().map(str::to_owned));
    // The counters of the request rate limiter in Monitoring (task 121).
    if let Err(error) = monitor.register(Box::new(context.rate_limit_source())) {
        swr_logging::system!(error, %error, "cannot register the rate limit counters");
    }
    let context = context
        .with_monitor(monitor)
        .with_logs(resources.logs.0, Some(resources.logs.1))
        .with_recordings(resources.recordings)
        .with_spectrum(resources.spectrum)
        // No service manager is integrated yet (packaging, milestone 10), so no restart control:
        // the restart resource answers `unsupported` and the interface says so.
        .with_config(
            ConfigServices::new(Arc::clone(configuration), None).with_save_check(Arc::new(
                crate::remote_sources::RemoteSourcesCheck::new(resources.devices.clone()),
            )),
        )
        .with_satellites(resources.satellites)
        .with_catalogs(resources.catalogs)
        .with_plugins(resources.plugins)
        .with_pipelines(resources.instances)
        .with_sdr(swr_api::SdrServices::new(resources.devices))
        .with_constellation(resources.constellation)
        .with_chain(resources.chain);
    let context = match resources.storage {
        Some((store, data_dir)) => context.with_storage(store, data_dir),
        None => context,
    };
    let (reception_database, reception_events) = resources.receptions;
    let (alert_database, alert_events, alert_delivery) = resources.alerts;
    let context = match resources.text_search {
        Some((index, database)) => context.with_text_search(index, database),
        None => context,
    };
    let context = context
        .with_alerts(alert_database, alert_events)
        .with_alert_delivery(Arc::new(alert_delivery))
        .with_receptions(reception_database, reception_events)
        .with_alignment(resources.quality.0.clone())
        .with_ui_preferences(resources.quality.0.clone())
        // An outbound request (task 110): used only while
        // `antenna.orbitalData.enabled` is on, which it is not by default.
        .with_orbital(
            resources.quality.0.clone(),
            Some(Arc::new(crate::orbital::HttpFetcher)),
        )
        // The World Magnetic Model kept in the data directory; downloaded only when an operator
        // asks for an update.
        .with_magnetic(
            std::path::PathBuf::from(&configuration.startup().general.data_dir).join("magnetic"),
            Some(Arc::new(crate::orbital::HttpFetcher)),
        )
        .with_quality(resources.quality.0, resources.quality.1)
        .with_metrics(resources.metrics);
    let context = match resources.images {
        Some((index, database)) => context.with_images(index, database),
        None => context,
    };
    let context = match resources.product_rules {
        Some(runner) => context.with_enhanced_products(runner),
        None => context,
    };
    let context = match resources.backups {
        Some(backups) => context.with_backups(backups),
        None => context,
    };
    let context = context.with_recovery(resources.recovery);
    let context = match resources.retention {
        Some(retention) => context.with_retention(retention),
        None => context,
    };
    // The product types the retention form offers beside those in the store (task 257): the ones
    // the receiving plugin delivers, the images (and the original image files) apart from the rest.
    let context = context.with_product_types(
        swr_plugin_goes_hrit::selection::PRODUCT_TYPES
            .iter()
            .map(|(product_type, kind)| swr_api::ProductTypeInfo {
                product_type: (*product_type).to_owned(),
                image: matches!(
                    kind,
                    swr_plugin_goes_hrit::StoredKind::Images
                        | swr_plugin_goes_hrit::StoredKind::OriginalImages
                ),
            })
            .collect(),
    );
    let context = match resources.auth {
        Some(auth) => context.with_auth(auth),
        None => context,
    };
    let context = if resources.accounts_known {
        context
    } else {
        context.without_accounts()
    };
    let context = match plan.tls() {
        Some(tls) => context.with_certificate(tls.clone()),
        None => context,
    };
    // The scheduled refresh stops after the API (it uses the same context) and before the
    // database; the list is in start order, and the API is last.
    vec![
        Box::new(crate::orbital::OrbitalRefreshService::new(
            context.clone(),
            threads,
        )),
        Box::new(ApiServer::new(plan, context)),
    ]
}

/// The Satellite Manager over the built-in profiles. A profile that fails validation is reported
/// in the log and skipped; the application starts with the others.
fn satellite_manager() -> Arc<SatelliteManager> {
    let catalog = Catalog::builtin();
    for skipped in catalog.skipped() {
        swr_logging::system!(
            warn,
            profile = skipped.origin.as_str(),
            reasons = skipped.reasons.join("; ").as_str(),
            "a built-in satellite profile is not valid and was skipped"
        );
    }
    swr_logging::system!(
        info,
        profiles = catalog.profiles().len(),
        skipped = catalog.skipped().len(),
        "satellite profiles loaded"
    );
    Arc::new(SatelliteManager::new(catalog))
}

async fn supervise(services: Vec<Box<dyn Service>>) -> ExitStatus {
    let mut terminator = match Terminator::install() {
        Ok(terminator) => terminator,
        Err(error) => {
            swr_logging::system!(error, %error, "cannot register the termination signal handlers");
            return ExitStatus::Startup;
        }
    };
    let shutdown = ShutdownSignal::new();
    let mut lifecycle = Lifecycle::new(services);
    if let Err(failure) = lifecycle.start(&shutdown, SHUTDOWN_TIMEOUT) {
        swr_logging::system!(error,
            service = failure.service,
            message = failure.message,
            rollback = ?failure.rollback,
            "service failed to start"
        );
        return ExitStatus::Startup;
    }
    swr_logging::system!(info, "ready");

    let reason = terminator.wait().await;
    swr_logging::system!(info, reason, "termination requested, stopping");
    shutdown.trigger();
    let stopping = tokio::task::spawn_blocking(move || lifecycle.stop(SHUTDOWN_TIMEOUT));
    let status = tokio::select! {
        outcome = stopping => match outcome {
            Ok(StopOutcome::Clean) => ExitStatus::Success,
            Ok(StopOutcome::TimedOut(service)) => {
                swr_logging::system!(error, service, "shutdown timed out");
                ExitStatus::ShutdownForced
            }
            Err(error) => {
                swr_logging::system!(error, %error, "shutdown task failed");
                ExitStatus::Fatal
            }
        },
        second = terminator.wait() => {
            swr_logging::system!(error, signal = second, "second termination signal, forcing exit");
            ExitStatus::ShutdownForced
        }
    };
    swr_logging::system!(info, reason, exit_code = status.code(), "stopped");
    status
}

/// Drops the operating state recorded for an instance a saved configuration removes (task 342).
/// Called by the autostart thread, never by a runtime worker.
fn forget_removed_instances(database: &swr_storage::db::Database) -> crate::instances::RemovedHook {
    let database = database.clone();
    Arc::new(move |name: &str| {
        if let Err(error) = swr_storage::recovery::delete_state_blocking(
            &database,
            swr_api::OPERATING_STATE_PARTICIPANT,
            name,
        ) {
            swr_logging::system!(
                warn,
                code = error.code(),
                "the operating state of a removed pipeline instance could not be dropped"
            );
        }
    })
}

/// One line each time the measurements without a history change (task 425), identifiers only.
fn log_left_out(left_out: &[swr_monitor::LeftOut]) {
    let names = |reason| {
        left_out
            .iter()
            .filter(|entry| entry.reason == reason)
            .map(|entry| entry.name)
            .collect::<Vec<_>>()
    };
    let cap = names(swr_monitor::LeftOutReason::Cap);
    let not_selected = names(swr_monitor::LeftOutReason::NotSelected);
    swr_logging::system!(
        info,
        "metrics history: {} measurements left out because it keeps at most {} [{}]; {} not \
         selected in the configuration [{}]",
        cap.len(),
        swr_monitor::MAX_SERIES,
        cap.join(", "),
        not_selected.len(),
        not_selected.join(", ")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runtime_is_sized_by_the_profile_and_its_overrides() {
        use swr_core::{Board, OsFamily, PlatformDescription, PlatformInfo, ProfileOverrides};
        let pi3 = PlatformDescription::from_identification(
            PlatformInfo::new(None, None, "aarch64", None),
            OsFamily::Linux,
        )
        .with_board(Board::RaspberryPi3);
        let platform = Platform::from_description(pi3.clone(), &ProfileOverrides::new());
        assert_eq!(runtime_threads(&platform), (1, 8));
        let mut overrides = ProfileOverrides::new();
        overrides.set(Parameter::RuntimeWorkerThreads, 2).unwrap();
        let platform = Platform::from_description(pi3, &overrides);
        assert_eq!(runtime_threads(&platform), (2, 8));
        let detected = Platform::detect(std::path::Path::new("."), &ProfileOverrides::new());
        let (workers, blocking) = runtime_threads(&detected);
        assert!((1..=64).contains(&workers) && (4..=512).contains(&blocking));
    }

    #[test]
    fn only_a_build_without_optimizations_warns_at_startup() {
        assert_eq!(unoptimized_build_warning(true), None);
        let warning = unoptimized_build_warning(false).unwrap();
        assert!(warning.contains("lose samples") && warning.contains("--release"));
        assert_eq!(OPTIMIZED_BUILD, !cfg!(debug_assertions));
    }

    #[test]
    fn every_configured_level_maps_to_its_tracing_level() {
        assert_eq!(tracing_level(LogLevel::Error), tracing::Level::ERROR);
        assert_eq!(tracing_level(LogLevel::Warning), tracing::Level::WARN);
        assert_eq!(tracing_level(LogLevel::Information), tracing::Level::INFO);
        assert_eq!(tracing_level(LogLevel::Debug), tracing::Level::DEBUG);
        assert_eq!(tracing_level(LogLevel::Trace), tracing::Level::TRACE);
    }
}
