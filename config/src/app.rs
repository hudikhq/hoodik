use std::fs::{self, DirBuilder};

use url::Url;

use crate::{
    helpers::{absolute_path, remove_trailing_slash},
    vars::Vars,
};

#[derive(Debug, Clone)]
pub struct AppConfig {
    /// DATA_DIR where encrypted blobs for the local storage provider are stored.
    ///
    /// When `CONFIG_DIR` is unset this directory also holds the SQLite database,
    /// generated TLS files, and other app config.
    ///
    /// *required*
    pub data_dir: String,

    /// CONFIG_DIR for the SQLite database, generated TLS key and certificate,
    /// and other app config such as `settings.json`.
    ///
    /// *optional*
    ///
    /// When unset, this is the same path as `data_dir`, so nothing moves.
    /// Encrypted blobs always stay in `data_dir`.
    pub config_dir: String,

    /// Set when `CONFIG_DIR` and `DATA_DIR` are different directories and both
    /// already contain `sqlite.db`. The database in `config_dir` is used.
    pub sqlite_db_warning: Option<String>,

    /// DATABASE_URL connection info for Postgres database
    ///
    /// *optional*
    ///
    /// default: uses sqlite instead of postgres
    pub database_url: Option<String>,

    /// HTTP_PORT where the application will listen at
    ///
    /// *optional*
    ///
    /// default: 5443
    pub port: i32,

    /// HTTP_ADDRESS address where the application will address
    /// this represents the IP address that the application
    /// will listen to when running.
    ///
    /// In Docker image this will be automatically set to 0.0.0.0
    /// and you shouldn't set this unless you are deploying the application
    /// by yourself outside of the docker image.
    ///
    /// *optional*
    ///
    /// default: localhost
    pub address: String,

    /// APP_URL, this is the URL of the application.
    /// When you are running in production this should be the URL
    /// to your application.
    ///
    /// *optional*
    ///
    /// default: https://{HTTP_ADDRESS}:{HTTP_PORT}
    pub app_url: Url,

    /// APP_CLIENT_URL this is the URL of the client application.
    /// This is mostly used while developing and in production this should
    /// ideally be the same as the APP_URL to get the provided
    /// web client interface.
    ///
    /// This will also be used for any kind of calls to actions, like links
    /// from emails will be pointing to this URL with the proper path.
    ///
    /// *optional*
    ///
    /// default: APP_URL
    pub client_url: Url,

    /// APP_NAME
    /// This is the name of the application, it will be automatically
    /// filled if it hasn't been provided in the env to be something else then Hoodik
    pub name: String,

    /// APP_VERSION
    /// if this is left empty it will be automatically filled with the version
    /// from the Cargo.toml file.
    pub version: String,

    /// STORAGE_PROVIDER — which storage backend to use for file chunks.
    ///
    /// *optional*
    ///
    /// default: local
    ///
    /// possible values: local, s3
    pub storage_provider: String,

    /// MAX_FILE_VERSIONS — how many historical versions to retain per
    /// editable file. The active version is always preserved; this cap
    /// only affects historical snapshots created on each edit. When
    /// exceeded, the oldest historical version is pruned (database row
    /// + on-disk chunk directory) right after a successful finalize.
    ///
    /// *optional*
    ///
    /// default: 30
    pub max_file_versions: usize,

    /// WORKERS — number of HTTP worker threads to spawn.
    ///
    /// *optional*
    ///
    /// When unset, Actix spawns one worker per logical CPU. Set this to cap the
    /// thread count on shared hosts that pack many instances onto one box, where
    /// one-worker-per-core would oversubscribe the machine.
    pub workers: Option<usize>,

    /// STORAGE_INSTANCE_QUOTA_BYTES — ceiling on the total owner-attributed
    /// bytes stored across the whole instance, independent of any per-user
    /// quota. Enforced at every file-creation entry point.
    ///
    /// *optional*
    ///
    /// When unset only per-user quotas apply, which is the standard
    /// self-hosted case.
    pub storage_instance_quota_bytes: Option<u64>,

    /// TAR_TRANSFER_DISABLED: refuse `?format=tar`, so clients move chunks one
    /// request at a time instead of bundling them into a single archive.
    ///
    /// The bundle is an optimisation — one request instead of N — and it is
    /// the wrong one behind a proxy that caps request size. Cloudflare Tunnel
    /// stops at 100 MB, and a tar of a larger file dies there while the same
    /// file uploads fine a chunk at a time. Clients read the matching
    /// capability and skip the archive entirely rather than learning this from
    /// a failure.
    ///
    /// Phrased as a disable so that not setting it leaves the faster path on.
    ///
    /// *optional*
    ///
    /// default: false
    pub tar_transfer_disabled: bool,

    /// MAILER_DISABLE_TEST — hide the admin "send test email" action and reject
    /// its endpoint.
    ///
    /// *optional*
    ///
    /// default: false
    ///
    /// Set on hosted deployments where the mailer is shared infrastructure and
    /// a tenant admin repeatedly hitting the test button would amount to
    /// self-inflicted mail spam.
    pub mailer_disable_test: bool,
}

impl AppConfig {
    pub(crate) fn new(vars: &mut Vars) -> Self {
        let data_dir = vars.var_default::<String>("DATA_DIR", "".to_string());
        let config_dir = vars.maybe_var::<String>("CONFIG_DIR");
        let database_url = vars.maybe_var("DATABASE_URL");
        let address = vars
            .var_default("HTTP_ADDRESS", "localhost".to_string())
            .get();
        let port = vars.var_default("HTTP_PORT", 5443).get();
        let name = vars.var_default("APP_NAME", "Hoodik".to_string());
        let version = vars.get_version();
        let app_url = vars
            .var_default::<Url>(
                "APP_URL",
                Url::parse(&format!("https://{address}:{port}")).unwrap(),
            )
            .get();

        let client_url = vars.var_default("APP_CLIENT_URL", app_url.clone()).get();
        let storage_provider = vars
            .var_default("STORAGE_PROVIDER", "local".to_string())
            .get();
        let max_file_versions = vars.var_default::<usize>("MAX_FILE_VERSIONS", 30).get();
        let workers = vars.maybe_var::<usize>("WORKERS");
        let storage_instance_quota_bytes = vars.maybe_var::<u64>("STORAGE_INSTANCE_QUOTA_BYTES");
        let mailer_disable_test = vars.var_default("MAILER_DISABLE_TEST", false).get();
        let tar_transfer_disabled = vars.var_default("TAR_TRANSFER_DISABLED", false).get();

        vars.panic_if_errors("AppConfig");

        let data_dir = data_dir.get();
        let config_dir = config_dir.maybe_get().unwrap_or_else(|| data_dir.clone());

        Self {
            port,
            address,
            data_dir,
            config_dir,
            sqlite_db_warning: None,
            database_url: database_url.maybe_get(),
            name: name.get(),
            version,
            app_url,
            client_url,
            storage_provider,
            max_file_versions,
            workers: workers.maybe_get(),
            storage_instance_quota_bytes: storage_instance_quota_bytes.maybe_get(),
            mailer_disable_test,
            tar_transfer_disabled,
        }
        .set_env()
    }

    /// Cleanup the data directory
    #[cfg(feature = "mock")]
    pub fn cleanup(&self) {
        log::debug!("Trying to cleanup the data directory: {}", &self.data_dir);

        match fs::remove_dir_all(&self.data_dir) {
            Ok(_) => (),
            Err(_e) => (),
        }

        if self.config_dir != self.data_dir {
            match fs::remove_dir_all(&self.config_dir) {
                Ok(_) => (),
                Err(_e) => (),
            }
        }
    }

    /// Once the application starts, this will make sure the data_dir actually
    /// exists and its writeable, it will try to create it if possible, but if
    /// it fails it will panic. When `CONFIG_DIR` is its own directory, that
    /// path is created the same way.
    pub fn ensure_data_dir(&mut self, data_dir: Option<String>) {
        let config_tracks_data = self.config_dir == self.data_dir;
        let data_dir = data_dir.unwrap_or_else(|| self.data_dir.clone());

        self.data_dir = prepare_dir(
            &data_dir,
            "DATA_DIR is not writeable to the application, aborting...",
        );

        if config_tracks_data {
            self.config_dir = self.data_dir.clone();
        } else {
            let config_dir = self.config_dir.clone();
            self.config_dir = prepare_dir(
                &config_dir,
                "CONFIG_DIR is not writeable to the application, aborting...",
            );
        }

        self.note_ignored_sqlite_db();
    }

    /// SQLite URL used when `DATABASE_URL` is not set. The file is in `config_dir`.
    pub fn sqlite_database_url(&self) -> String {
        format!("sqlite:{}/sqlite.db?mode=rwc", self.config_dir)
    }

    /// Prefer an existing database in `CONFIG_DIR` over one left in `DATA_DIR`.
    /// No files are moved. The warning is empty unless both files exist.
    fn note_ignored_sqlite_db(&mut self) {
        self.sqlite_db_warning = None;

        if self.database_url.is_some() || self.config_dir == self.data_dir {
            return;
        }

        let config_db = std::path::Path::new(&self.config_dir).join("sqlite.db");
        let data_db = std::path::Path::new(&self.data_dir).join("sqlite.db");

        if !config_db.is_file() || !data_db.is_file() {
            return;
        }

        if let (Ok(config_canon), Ok(data_canon)) = (
            std::fs::canonicalize(&config_db),
            std::fs::canonicalize(&data_db),
        ) {
            if config_canon == data_canon {
                return;
            }
        }

        self.sqlite_db_warning = Some(format!(
            "SQLite database exists in both CONFIG_DIR ({}) and DATA_DIR ({}). Using the database in CONFIG_DIR. The database in DATA_DIR is ignored and was not moved.",
            config_db.display(),
            data_db.display()
        ));
    }

    /// Set database url in the env if it wasn't already for the migration
    fn set_env(self) -> Self {
        if let Some(db) = &self.database_url {
            std::env::set_var("DATABASE_URL", db);
        } else {
            std::env::set_var("DATABASE_URL", self.sqlite_database_url());
        }

        self
    }
}

fn prepare_dir(path: &str, readonly_message: &str) -> String {
    let path =
        absolute_path(path).unwrap_or_else(|| panic!("Couldn't get absolute path for '{path}'"));

    match DirBuilder::new().recursive(true).create(&path) {
        Ok(_) => (),
        Err(e) => println!("Error creating directory: {e:?}"),
    };

    let metadata = fs::metadata(&path).unwrap_or_else(|e| {
        panic!("Got error when attempting to get metadata of a data dir '{path}': {e}")
    });

    if metadata.permissions().readonly() {
        panic!("{readonly_message}");
    }

    remove_trailing_slash(path)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use super::*;
    use crate::ssl::SslConfig;
    use crate::vars::Vars;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct RmDir(PathBuf);

    impl Drop for RmDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn with_env<T>(pairs: &[(&str, Option<&str>)], f: impl FnOnce() -> T) -> T {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
        let saved: Vec<(String, Option<String>)> = pairs
            .iter()
            .map(|(key, _)| ((*key).to_string(), std::env::var(key).ok()))
            .collect();

        for (key, value) in pairs {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));

        for (key, value) in saved {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }

        match result {
            Ok(value) => value,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }

    fn app_env(data_dir: &str, config_dir: Option<&str>) -> Vec<(&'static str, Option<String>)> {
        vec![
            ("DATA_DIR", Some(data_dir.to_string())),
            ("CONFIG_DIR", config_dir.map(str::to_string)),
            ("DATABASE_URL", None),
            ("HTTP_ADDRESS", Some("127.0.0.1".to_string())),
            ("HTTP_PORT", Some("5443".to_string())),
            ("APP_URL", Some("https://127.0.0.1:5443".to_string())),
            ("APP_CLIENT_URL", None),
            ("APP_NAME", None),
            ("STORAGE_PROVIDER", Some("local".to_string())),
            ("MAX_FILE_VERSIONS", None),
            ("WORKERS", None),
            ("STORAGE_INSTANCE_QUOTA_BYTES", None),
            ("MAILER_DISABLE_TEST", None),
            ("TAR_TRANSFER_DISABLED", None),
            ("SSL_CERT_FILE", None),
            ("SSL_KEY_FILE", None),
            ("SSL_DISABLED", None),
        ]
    }

    fn load_app(data_dir: &str, config_dir: Option<&str>) -> (AppConfig, SslConfig) {
        let owned = app_env(data_dir, config_dir);
        let pairs: Vec<(&str, Option<&str>)> = owned
            .iter()
            .map(|(key, value)| (*key, value.as_deref()))
            .collect();

        with_env(&pairs, || {
            let mut vars = Vars::create("test", "0.0.0", "test");
            let app = AppConfig::new(&mut vars);
            let ssl = SslConfig::new(&app, &mut vars);
            (app, ssl)
        })
    }

    #[test]
    fn config_dir_defaults_to_data_dir() {
        let (app, ssl) = load_app("/tmp/hoodik-data", None);

        assert_eq!(app.data_dir, "/tmp/hoodik-data");
        assert_eq!(app.config_dir, app.data_dir);
        assert!(app.sqlite_db_warning.is_none());
        assert_eq!(
            app.sqlite_database_url(),
            "sqlite:/tmp/hoodik-data/sqlite.db?mode=rwc"
        );
        assert_eq!(ssl.cert_file, "/tmp/hoodik-data/hoodik.crt.pem");
        assert_eq!(ssl.key_file, "/tmp/hoodik-data/hoodik.key.pem");
    }

    #[test]
    fn config_dir_keeps_database_and_tls_out_of_data_dir() {
        let (app, ssl) = load_app("/tmp/hoodik-data", Some("/tmp/hoodik-config"));

        assert_eq!(app.data_dir, "/tmp/hoodik-data");
        assert_eq!(app.config_dir, "/tmp/hoodik-config");
        assert_eq!(
            app.sqlite_database_url(),
            "sqlite:/tmp/hoodik-config/sqlite.db?mode=rwc"
        );
        assert_eq!(ssl.cert_file, "/tmp/hoodik-config/hoodik.crt.pem");
        assert_eq!(ssl.key_file, "/tmp/hoodik-config/hoodik.key.pem");
    }

    #[test]
    fn sqlite_warning_when_both_directories_have_a_database() {
        let root = std::env::temp_dir().join(format!("hoodik-cfg-{}", std::process::id()));
        let _cleanup = RmDir(root.clone());
        let data_dir = root.join("data");
        let config_dir = root.join("config");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&config_dir).unwrap();

        let data = data_dir.to_string_lossy().to_string();
        let config = config_dir.to_string_lossy().to_string();

        std::fs::write(data_dir.join("sqlite.db"), b"old").unwrap();
        let (mut only_old, _) = load_app(&data, Some(&config));
        only_old.ensure_data_dir(None);
        assert!(only_old.sqlite_db_warning.is_none());
        assert_ne!(only_old.config_dir, only_old.data_dir);
        assert_eq!(
            only_old.sqlite_database_url(),
            format!("sqlite:{}/sqlite.db?mode=rwc", only_old.config_dir)
        );

        std::fs::write(config_dir.join("sqlite.db"), b"new").unwrap();
        let (mut both, _) = load_app(&data, Some(&config));
        both.ensure_data_dir(None);

        let warning = both
            .sqlite_db_warning
            .clone()
            .expect("both databases should warn");
        assert!(warning.contains("CONFIG_DIR"), "{warning}");
        assert!(warning.contains("DATA_DIR"), "{warning}");
        assert!(warning.contains("ignored"), "{warning}");
        assert!(warning.contains(&both.config_dir), "{warning}");
        assert!(warning.contains(&both.data_dir), "{warning}");
        assert_eq!(
            both.sqlite_database_url(),
            format!("sqlite:{}/sqlite.db?mode=rwc", both.config_dir)
        );
    }
}
