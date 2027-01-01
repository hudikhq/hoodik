pub mod app;
pub mod auth;
pub mod config;
pub mod direct;
pub mod email;
pub(crate) mod helpers;
pub mod s3;
pub mod ssl;
pub mod vars;

use helpers::remove_trailing_slash;

pub use crate::config::Config;

#[cfg(test)]
pub(crate) static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Config {
    pub fn get_app_name(&self) -> String {
        self.app.name.clone()
    }

    pub fn get_app_version(&self) -> String {
        self.app.version.clone()
    }

    pub fn get_app_url(&self) -> String {
        remove_trailing_slash(self.app.app_url.to_string())
    }

    pub fn get_client_url(&self) -> String {
        remove_trailing_slash(self.app.client_url.to_string())
    }

    pub fn get_full_bind_address(&self) -> String {
        format!("{}:{}", self.app.address, self.app.port)
    }

    /// Bind address with `https://` when TLS is on and `http://` when `SSL_DISABLED` is set.
    fn listen_url(&self) -> String {
        let scheme = if self.ssl.disabled { "http" } else { "https" };
        let address = &self.app.address;
        let port = self.app.port;

        if address.contains(':') && !address.starts_with('[') {
            format!("{scheme}://[{address}]:{port}")
        } else {
            format!("{scheme}://{address}:{port}")
        }
    }

    pub fn announce(&self) {
        println!(
            "Starting {} v{} on {}",
            self.get_app_name(),
            self.get_app_version(),
            self.listen_url()
        );

        println!("-- Using data_dir: {}", self.app.data_dir);

        if self.app.config_dir != self.app.data_dir {
            println!("-- Using config_dir: {}", self.app.config_dir);
        }

        if let Some(warning) = &self.app.sqlite_db_warning {
            println!("-- WARNING: {warning}");
        }

        match self.app.storage_provider.as_str() {
            "s3" => {
                if let Some(ref s3) = self.s3 {
                    println!(
                        "-- Storage provider: s3 (bucket: {}, region: {})",
                        s3.bucket, s3.region
                    );
                }
            }
            _ => {
                println!("-- Storage provider: local");
            }
        }

        if self.ssl.disabled {
            println!("-- SSL is disabled");
        } else {
            println!("-- Using ssl cert: {}", self.ssl.cert_file);
            println!("-- Using ssl key: {}", self.ssl.key_file);
        }

        println!("-- RUST_LOG={:?}", std::env::var("RUST_LOG").ok());
        println!("------------------------------------------");
    }

    /// Emit any warnings collected during configuration initialization.
    /// Call this after env_logger::init() to ensure warnings are visible.
    pub fn emit_warnings(&self) {
        for warning in &self.warnings {
            log::warn!("{}", warning);
        }

        if let Some(warning) = &self.app.sqlite_db_warning {
            log::warn!("{warning}");
        }
    }
}
