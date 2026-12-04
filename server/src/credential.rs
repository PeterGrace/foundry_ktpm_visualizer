//! Azure credential chain: service principal, then managed identity, then developer tools.
//!
//! Stable `azure_identity` has no `DefaultAzureCredential`, so the step is chosen once at
//! startup from the environment, and logged.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use azure_core::credentials::{Secret, TokenCredential};
use azure_identity::{
    ClientSecretCredential, DeveloperToolsCredential, ManagedIdentityCredential, ManagedIdentityCredentialOptions,
    UserAssignedId,
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// ARM scope for bearer tokens.
pub const ARM_SCOPE: &str = "https://management.azure.com/.default";

/// Which credential the chain picked. Holds no secrets, so it is safe to log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    ServicePrincipal { tenant_id: String, client_id: String },
    ManagedIdentity { client_id: Option<String> },
    DeveloperTools,
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Choice::ServicePrincipal { tenant_id, client_id } => {
                write!(f, "service principal (client {client_id}, tenant {tenant_id})")
            }
            Choice::ManagedIdentity { client_id: Some(id) } => write!(f, "managed identity (user-assigned {id})"),
            Choice::ManagedIdentity { client_id: None } => write!(f, "managed identity (system-assigned)"),
            Choice::DeveloperTools => write!(f, "developer tools (az / azd login)"),
        }
    }
}

/// Picks the first chain step whose environment is present.
pub fn choose(get: impl Fn(&str) -> Option<String>) -> Choice {
    let var = |k: &str| get(k).filter(|v| !v.trim().is_empty());
    if let (Some(tenant_id), Some(client_id), Some(_)) = (
        var("AZURE_TENANT_ID"),
        var("AZURE_CLIENT_ID"),
        var("AZURE_CLIENT_SECRET"),
    ) {
        return Choice::ServicePrincipal { tenant_id, client_id };
    }
    if var("IDENTITY_ENDPOINT").is_some() || var("KTPM_MANAGED_IDENTITY").is_some_and(|v| v == "1") {
        return Choice::ManagedIdentity {
            client_id: var("AZURE_CLIENT_ID"),
        };
    }
    Choice::DeveloperTools
}

/// Builds the chosen credential. Reads the client secret through `get` only here.
pub fn build(choice: &Choice, get: impl Fn(&str) -> Option<String>) -> Result<Arc<dyn TokenCredential>, String> {
    let cred: Arc<dyn TokenCredential> = match choice {
        Choice::ServicePrincipal { tenant_id, client_id } => {
            let secret = get("AZURE_CLIENT_SECRET").ok_or("AZURE_CLIENT_SECRET is not set")?;
            ClientSecretCredential::new(tenant_id, client_id.clone(), Secret::new(secret), None)
                .map_err(|e| format!("service principal credential: {e}"))?
        }
        Choice::ManagedIdentity { client_id } => {
            ManagedIdentityCredential::new(Some(ManagedIdentityCredentialOptions {
                user_assigned_id: client_id.clone().map(UserAssignedId::ClientId),
                ..Default::default()
            }))
            .map_err(|e| format!("managed identity credential: {e}"))?
        }
        Choice::DeveloperTools => {
            DeveloperToolsCredential::new(None).map_err(|e| format!("developer tools credential: {e}"))?
        }
    };
    Ok(cred)
}

/// A source of ARM bearer tokens; a seam for tests.
pub trait TokenSource: Send + Sync {
    fn token(&self) -> BoxFuture<'_, Result<String, String>>;
}

/// Tokens from an Azure credential. The credential caches them until near expiry.
pub struct AzureTokens(pub Arc<dyn TokenCredential>);

impl TokenSource for AzureTokens {
    fn token(&self) -> BoxFuture<'_, Result<String, String>> {
        Box::pin(async move {
            self.0
                .get_token(&[ARM_SCOPE], None)
                .await
                .map(|t| t.token.secret().to_owned())
                .map_err(|e| format!("Azure token: {e}"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn pick(pairs: &[(&str, &str)]) -> Choice {
        let env: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        choose(|k| env.get(k).cloned())
    }

    #[test]
    fn service_principal_needs_all_three() {
        let sp = [
            ("AZURE_TENANT_ID", "t"),
            ("AZURE_CLIENT_ID", "c"),
            ("AZURE_CLIENT_SECRET", "s"),
        ];
        assert_eq!(
            pick(&sp),
            Choice::ServicePrincipal {
                tenant_id: "t".into(),
                client_id: "c".into()
            }
        );
        assert_eq!(pick(&sp[..2]), Choice::DeveloperTools);
        assert_eq!(
            pick(&[
                ("AZURE_TENANT_ID", "t"),
                ("AZURE_CLIENT_ID", "c"),
                ("AZURE_CLIENT_SECRET", " ")
            ]),
            Choice::DeveloperTools
        );
    }

    #[test]
    fn service_principal_wins_over_managed_identity() {
        let both = [
            ("AZURE_TENANT_ID", "t"),
            ("AZURE_CLIENT_ID", "c"),
            ("AZURE_CLIENT_SECRET", "s"),
            ("IDENTITY_ENDPOINT", "http://169.254.169.254"),
        ];
        assert!(matches!(pick(&both), Choice::ServicePrincipal { .. }));
    }

    #[test]
    fn managed_identity_when_the_host_signals_one() {
        assert_eq!(
            pick(&[("IDENTITY_ENDPOINT", "http://x")]),
            Choice::ManagedIdentity { client_id: None }
        );
        assert_eq!(
            pick(&[("KTPM_MANAGED_IDENTITY", "1"), ("AZURE_CLIENT_ID", "u")]),
            Choice::ManagedIdentity {
                client_id: Some("u".into())
            }
        );
        assert_eq!(pick(&[("KTPM_MANAGED_IDENTITY", "0")]), Choice::DeveloperTools);
    }

    #[test]
    fn developer_tools_otherwise() {
        assert_eq!(pick(&[]), Choice::DeveloperTools);
    }

    #[test]
    fn display_never_contains_the_secret() {
        let c = pick(&[
            ("AZURE_TENANT_ID", "t"),
            ("AZURE_CLIENT_ID", "c"),
            ("AZURE_CLIENT_SECRET", "hunter2"),
        ]);
        assert!(!format!("{c} {c:?}").contains("hunter2"));
    }
}
