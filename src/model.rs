//! Parsing and classification of `az cognitiveservices usage list` output.

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct UsageFile {
    pub value: Vec<RawUsage>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawUsage {
    pub current_value: f64,
    pub limit: f64,
    pub name: RawName,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawName {
    pub value: String,
    pub localized_value: String,
}

/// Where a deployment of this SKU serves traffic from. Order = section order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    Global,
    DataZone,
    Regional,
    Account,
}

impl Scope {
    pub const ALL: [Scope; 4] = [Scope::Global, Scope::DataZone, Scope::Regional, Scope::Account];

    pub fn label(self) -> &'static str {
        match self {
            Scope::Global => "Global",
            Scope::DataZone => "Data Zone",
            Scope::Regional => "Regional",
            Scope::Account => "Account limits",
        }
    }

    pub fn class(self) -> &'static str {
        match self {
            Scope::Global => "global",
            Scope::DataZone => "datazone",
            Scope::Regional => "regional",
            Scope::Account => "account",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            Scope::Global => {
                "Served from Microsoft's global capacity. Usage is shared across the subscription (the same figure appears in every region), but limits and model availability vary by region: deploy where the model is offered with the most headroom."
            }
            Scope::DataZone => {
                "Served within the US data zone. Usage is shared across the zone's regions; limits vary per region. Use when traffic must stay in the US."
            }
            Scope::Regional => {
                "Served only from the region you deploy in; usage and limits are per region. Pick the region that has both the model and the headroom."
            }
            Scope::Account => "Per-subscription resource and deployment caps in each region.",
        }
    }

    fn from_sku(sku: &str) -> Scope {
        match sku {
            s if s.starts_with("Global") || s == "DeveloperTier" => Scope::Global,
            s if s.starts_with("DataZone") => Scope::DataZone,
            "Standard" | "ProvisionedManaged" | "Provisioned" => Scope::Regional,
            _ => Scope::Account,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitKind {
    Tpm,
    Rpm,
    Enqueued,
    Ptu,
    Count,
}

/// A quota unit: `kind`, and how many base units one quota unit stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Unit {
    pub kind: UnitKind,
    pub scale: f64,
}

impl Unit {
    /// Derive from the localized description, e.g. "Six Thousand Tokens Per Minute - o1".
    pub fn parse(desc: &str) -> Unit {
        let d = desc.to_ascii_lowercase();
        let scale = if d.contains("six thousand") {
            6_000.0
        } else if d.contains("ten thousand") {
            10_000.0
        } else {
            1_000.0
        };
        let (kind, scale) = if d.contains("throughput unit") {
            (UnitKind::Ptu, 1.0)
        } else if d.starts_with("enqueued") {
            (UnitKind::Enqueued, scale)
        } else if d.contains("tokens per minute") {
            (UnitKind::Tpm, scale)
        } else if d.contains("requests per minute") {
            (UnitKind::Rpm, 1.0)
        } else {
            (UnitKind::Count, 1.0)
        };
        Unit { kind, scale }
    }

    pub fn suffix(self) -> &'static str {
        match self.kind {
            UnitKind::Tpm => "TPM",
            UnitKind::Rpm => "RPM",
            UnitKind::Enqueued => "tokens",
            UnitKind::Ptu => "PTU",
            UnitKind::Count => "",
        }
    }

    /// Human amount for a raw quota value, e.g. 30000 K-TPM -> "30M TPM".
    pub fn format(self, raw: f64) -> String {
        let s = compact(raw * self.scale);
        match self.suffix() {
            "" => s,
            suf => format!("{s} {suf}"),
        }
    }

    /// Text describing the raw quota unit, for tooltips.
    pub fn describe(self) -> String {
        match self.kind {
            UnitKind::Tpm | UnitKind::Enqueued => format!("1 unit = {} {}", compact(self.scale), self.suffix()),
            UnitKind::Rpm => "1 unit = 1 request/min".into(),
            UnitKind::Ptu => "Provisioned throughput units".into(),
            UnitKind::Count => "Count".into(),
        }
    }
}

pub fn compact(v: f64) -> String {
    let a = v.abs();
    let (n, s) = if a >= 1e9 {
        (v / 1e9, "B")
    } else if a >= 1e6 {
        (v / 1e6, "M")
    } else if a >= 1e3 {
        (v / 1e3, "K")
    } else {
        (v, "")
    };
    let t = if n.fract().abs() < 0.05 || n.abs() >= 100.0 {
        format!("{n:.0}")
    } else {
        format!("{n:.1}")
    };
    format!("{t}{s}")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Quota {
    pub region: String,
    pub provider: String,
    pub sku: String,
    pub scope: Scope,
    /// Normalized model name, or a pool label when the quota is shared.
    pub model: String,
    /// Suffix marking a separate quota for the same model, e.g. `Azure` in `claude-haiku-4-5.Azure`.
    pub variant: Option<String>,
    pub pool: bool,
    pub description: String,
    pub unit: Unit,
    pub used: f64,
    pub limit: f64,
}

impl Quota {
    pub fn from_raw(region: &str, raw: RawUsage) -> Quota {
        let id = raw.name.value;
        let desc = raw.name.localized_value;
        let mut parts = id.split('.');
        let first = parts.next().unwrap_or_default().to_string();
        let (provider, sku) = match parts.next() {
            Some(sku) => (first, sku.to_string()),
            // Bare names like `AccountCount`.
            None => (String::from("Subscription"), first),
        };
        let rest: Vec<&str> = parts.collect();
        let mut model = rest.join(".");
        let mut variant = None;
        if let Some(m) = model.strip_suffix(".Azure") {
            model = m.to_string();
            variant = Some("Azure".to_string());
        }
        model = normalize_model(&model);
        let scope = Scope::from_sku(&sku);
        let pool = model.is_empty() || model == "Fireworks" || scope == Scope::Account;
        let model = match model.as_str() {
            "Fireworks" => "Fireworks (all FW models)".to_string(),
            "" | "Deployments" | "AccountCount" => desc.clone(),
            _ if scope == Scope::Account => format!("{model}: {desc}"),
            _ => model,
        };
        Quota {
            region: region.to_string(),
            provider,
            unit: Unit::parse(&desc),
            sku,
            scope,
            model,
            variant,
            pool,
            description: desc,
            used: raw.current_value,
            limit: raw.limit,
        }
    }

    pub fn available(&self) -> f64 {
        (self.limit - self.used).max(0.0)
    }

    /// Used / limit in 0..=1, or None when the limit is zero.
    pub fn utilization(&self) -> Option<f64> {
        (self.limit > 0.0).then(|| self.used / self.limit)
    }

    /// Identifies the quota within a region.
    pub fn key(&self) -> String {
        format!(
            "{}|{}|{}|{}",
            self.provider,
            self.sku,
            self.model,
            self.variant.as_deref().unwrap_or("")
        )
    }

    /// Model name with its variant, for display and search.
    pub fn label(&self) -> String {
        match &self.variant {
            Some(v) => format!("{} ({v})", self.model),
            None => self.model.clone(),
        }
    }
}

/// `gpt4.1-mini` (Standard SKUs) and `gpt-4.1-mini` (Batch SKUs) are one model.
fn normalize_model(m: &str) -> String {
    match m.strip_prefix("gpt") {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => format!("gpt-{rest}"),
        _ => m.to_string(),
    }
}

pub fn parse_file(region: &str, json: &str) -> Result<Vec<Quota>, serde_json::Error> {
    let file: UsageFile = serde_json::from_str(json)?;
    Ok(file.value.into_iter().map(|r| Quota::from_raw(region, r)).collect())
}

/// Lists the region files to load. Kept beside them in `public/data/`.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Manifest {
    pub regions: Vec<String>,
    #[serde(default)]
    pub generated: Option<String>,
    /// Served by `ktpm-server`: data comes from Azure, so the page polls.
    #[serde(default)]
    pub live: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(id: &str, desc: &str) -> Quota {
        Quota::from_raw(
            "eastus2",
            RawUsage {
                current_value: 10.0,
                limit: 40.0,
                name: RawName {
                    value: id.into(),
                    localized_value: desc.into(),
                },
            },
        )
    }

    #[test]
    fn parses_model_with_dots_and_azure_suffix() {
        let a = q(
            "AIServices.GlobalStandard.claude-opus-5-5.Azure",
            "Tokens Per Minute (thousands) - Claude Opus 5.5",
        );
        assert_eq!(
            (a.provider.as_str(), a.sku.as_str(), a.model.as_str()),
            ("AIServices", "GlobalStandard", "claude-opus-5-5")
        );
        assert_eq!(a.scope, Scope::Global);
        let b = q(
            "OpenAI.DataZoneStandard.gpt-5.4-mini",
            "One Thousand Tokens Per Minute - gpt-5.4-mini - DataZoneStandard",
        );
        assert_eq!((b.model.as_str(), b.scope), ("gpt-5.4-mini", Scope::DataZone));
    }

    #[test]
    fn classifies_scopes() {
        for (id, scope) in [
            ("OpenAI.Standard.gpt-4o-mini", Scope::Regional),
            ("OpenAI.ProvisionedManaged", Scope::Regional),
            ("OpenAI.GlobalBatch.o4-mini", Scope::Global),
            ("AIServices.DeveloperTier.MAI-Code-1.1-Flash-finetune", Scope::Global),
            ("AIServices.DataZoneProvisionedManaged.Fireworks", Scope::DataZone),
            ("AIServices.S0.AccountCount", Scope::Account),
            ("OpenAI.FineTuned.Deployments", Scope::Account),
            ("AccountCount", Scope::Account),
        ] {
            assert_eq!(q(id, "x").scope, scope, "{id}");
        }
    }

    #[test]
    fn normalizes_gpt_names_and_labels_pools() {
        assert_eq!(q("OpenAI.Standard.gpt4.1-mini", "x").model, "gpt-4.1-mini");
        let pool = q(
            "OpenAI.GlobalProvisionedManaged",
            "Global Provisioned Managed Throughput Unit",
        );
        assert!(pool.pool);
        assert_eq!(pool.model, "Global Provisioned Managed Throughput Unit");
        assert!(q("AIServices.GlobalStandard.Fireworks", "x").pool);
    }

    #[test]
    fn parses_units() {
        let cases = [
            ("Tokens Per Minute (thousands) - grok-3", UnitKind::Tpm, 1_000.0),
            (
                "Six Thousand Tokens Per Minute - o1 - GlobalStandard",
                UnitKind::Tpm,
                6_000.0,
            ),
            ("Ten Thousand Tokens Per Minute - x", UnitKind::Tpm, 10_000.0),
            ("Requests Per Minute - FLUX.2-pro", UnitKind::Rpm, 1.0),
            (
                "Enqueued prompt Ten Thousand Tokens Per Minute",
                UnitKind::Enqueued,
                10_000.0,
            ),
            ("Enqueued tokens (thousands) - gpt-5.1", UnitKind::Enqueued, 1_000.0),
            ("Data Zone Provisioned Managed Throughput Unit", UnitKind::Ptu, 1.0),
            ("Maximum Resources per Region", UnitKind::Count, 1.0),
        ];
        for (d, k, s) in cases {
            assert_eq!(Unit::parse(d), Unit { kind: k, scale: s }, "{d}");
        }
        assert_eq!(Unit::parse("Tokens Per Minute (thousands)").format(30_000.0), "30M TPM");
        assert_eq!(Unit::parse("Requests Per Minute").format(12.0), "12 RPM");
    }

    #[test]
    fn utilization_handles_zero_limit() {
        let mut a = q("OpenAI.Standard.gpt-4o", "x");
        assert_eq!(a.utilization(), Some(0.25));
        a.limit = 0.0;
        assert_eq!(a.utilization(), None);
        assert_eq!(a.available(), 0.0);
    }

    /// Tokens/requests rows get a real unit; every row has a display name.
    fn check_rows(rows: &[Quota]) {
        for r in rows {
            let d = r.description.to_ascii_lowercase();
            if d.contains("tokens") || d.contains("requests") {
                assert_ne!(r.unit.kind, UnitKind::Count, "{}", r.description);
            }
            assert!(!r.model.is_empty());
            // Model SKUs must not fall into the account bucket.
            if r.scope == Scope::Account {
                assert!(
                    matches!(r.sku.as_str(), "S0" | "FineTuned" | "AccountCount"),
                    "{}",
                    r.sku
                );
            }
        }
    }

    /// Normalization must not collapse two quotas of one region into one key.
    fn assert_unique(rows: &[Quota]) {
        let mut seen = std::collections::HashSet::new();
        for r in rows {
            assert!(seen.insert(r.key()), "duplicate key {} in {}", r.key(), r.region);
        }
    }

    #[test]
    fn fixture_parses() {
        let rows = parse_file("testregion", include_str!("../tests/fixtures/ktpm-testregion.json")).unwrap();
        assert!(rows.len() >= 10);
        check_rows(&rows);
        assert_unique(&rows);
    }

    /// Real snapshot (git-ignored) when present locally.
    #[test]
    fn local_snapshot_parses_if_present() {
        let Ok(dir) = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/public/data")) else {
            return;
        };
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(region) = name.strip_prefix("ktpm-").and_then(|n| n.strip_suffix(".json")) {
                let rows = parse_file(region, &std::fs::read_to_string(e.path()).unwrap()).unwrap();
                check_rows(&rows);
                assert_unique(&rows);
            }
        }
    }
}
