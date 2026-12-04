//! Server configuration from environment variables.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

/// Never ask Azure for a region more often than this.
pub const MIN_TTL: Duration = Duration::from_secs(60);
pub const DEFAULT_REGIONS: &str = "eastus,eastus2,westus,westus2,westus3";
pub const DEFAULT_LISTEN: &str = "127.0.0.1:8080";
pub const DEFAULT_STATIC_DIR: &str = "target/dx/ktpm-visualizer/release/web/public";

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub subscription_id: String,
    pub regions: Vec<String>,
    pub listen: SocketAddr,
    pub static_dir: PathBuf,
    pub ttl: Duration,
}

impl Config {
    /// Reads the configuration through `get` (an environment lookup), validating every value.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let nonempty = |k: &str| get(k).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());

        let subscription_id = nonempty("AZURE_SUBSCRIPTION_ID").ok_or("AZURE_SUBSCRIPTION_ID is required")?;
        if !subscription_id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Err("AZURE_SUBSCRIPTION_ID must be a subscription GUID".into());
        }

        let regions: Vec<String> = nonempty("KTPM_REGIONS")
            .unwrap_or_else(|| DEFAULT_REGIONS.into())
            .split(',')
            .map(|r| r.trim().to_owned())
            .filter(|r| !r.is_empty())
            .collect();
        if regions.is_empty() {
            return Err("KTPM_REGIONS lists no regions".into());
        }
        // Region names go into the ARM URL path and into our routes.
        if let Some(bad) = regions
            .iter()
            .find(|r| !r.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
        {
            return Err(format!(
                "KTPM_REGIONS: {bad:?} is not a region name (lowercase letters and digits only)"
            ));
        }

        let listen_raw = nonempty("KTPM_LISTEN").unwrap_or_else(|| DEFAULT_LISTEN.into());
        let listen = listen_raw
            .parse()
            .map_err(|e| format!("KTPM_LISTEN {listen_raw:?}: {e}"))?;

        let static_dir = PathBuf::from(nonempty("KTPM_STATIC_DIR").unwrap_or_else(|| DEFAULT_STATIC_DIR.into()));

        let ttl = match nonempty("KTPM_CACHE_TTL_SECS") {
            None => MIN_TTL,
            Some(v) => {
                let secs: u64 = v.parse().map_err(|e| format!("KTPM_CACHE_TTL_SECS {v:?}: {e}"))?;
                Duration::from_secs(secs).max(MIN_TTL)
            }
        };

        Ok(Self {
            subscription_id,
            regions,
            listen,
            static_dir,
            ttl,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const SUB: &str = "00000000-0000-0000-0000-000000000000";

    fn cfg(pairs: &[(&str, &str)]) -> Result<Config, String> {
        let env: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Config::from_lookup(|k| env.get(k).cloned())
    }

    #[test]
    fn defaults() {
        let c = cfg(&[("AZURE_SUBSCRIPTION_ID", SUB)]).unwrap();
        assert_eq!(c.regions, ["eastus", "eastus2", "westus", "westus2", "westus3"]);
        assert_eq!(c.listen, "127.0.0.1:8080".parse().unwrap());
        assert_eq!(c.ttl, MIN_TTL);
        assert_eq!(c.static_dir, PathBuf::from(DEFAULT_STATIC_DIR));
    }

    #[test]
    fn subscription_is_required_and_validated() {
        assert!(cfg(&[]).unwrap_err().contains("AZURE_SUBSCRIPTION_ID is required"));
        assert!(cfg(&[("AZURE_SUBSCRIPTION_ID", "  ")]).is_err());
        assert!(
            cfg(&[("AZURE_SUBSCRIPTION_ID", "abc/../x")])
                .unwrap_err()
                .contains("GUID")
        );
    }

    #[test]
    fn regions_are_parsed_and_validated() {
        let c = cfg(&[
            ("AZURE_SUBSCRIPTION_ID", SUB),
            ("KTPM_REGIONS", " eastus , swedencentral,"),
        ])
        .unwrap();
        assert_eq!(c.regions, ["eastus", "swedencentral"]);
        for bad in ["East US", "eastus/../x", "eastus?x=1", "EASTUS"] {
            let err = cfg(&[("AZURE_SUBSCRIPTION_ID", SUB), ("KTPM_REGIONS", bad)]).unwrap_err();
            assert!(err.contains("not a region name"), "{bad}: {err}");
        }
        assert!(cfg(&[("AZURE_SUBSCRIPTION_ID", SUB), ("KTPM_REGIONS", ",,")]).is_err());
    }

    #[test]
    fn ttl_never_drops_below_a_minute() {
        let ttl = |v| {
            cfg(&[("AZURE_SUBSCRIPTION_ID", SUB), ("KTPM_CACHE_TTL_SECS", v)])
                .unwrap()
                .ttl
        };
        assert_eq!(ttl("5"), MIN_TTL);
        assert_eq!(ttl("0"), MIN_TTL);
        assert_eq!(ttl("300"), Duration::from_secs(300));
        assert!(cfg(&[("AZURE_SUBSCRIPTION_ID", SUB), ("KTPM_CACHE_TTL_SECS", "soon")]).is_err());
    }

    #[test]
    fn listen_is_validated() {
        let c = cfg(&[("AZURE_SUBSCRIPTION_ID", SUB), ("KTPM_LISTEN", "0.0.0.0:9000")]).unwrap();
        assert_eq!(c.listen.port(), 9000);
        assert!(cfg(&[("AZURE_SUBSCRIPTION_ID", SUB), ("KTPM_LISTEN", "nope")]).is_err());
    }
}
