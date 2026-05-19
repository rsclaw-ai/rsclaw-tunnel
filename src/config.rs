use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, bail};

use crate::server::ServerArgs;

#[derive(Debug, Clone)]
pub struct ServerSettings {
    pub listen: SocketAddr,
    pub register_tokens: Vec<String>,
    pub a2a_auth_file: Option<PathBuf>,
    pub allow_open_registration: bool,
    pub max_streams_per_tunnel: usize,
    pub max_request_body_bytes: usize,
    pub requests_per_minute_per_tunnel: u32,
    pub requests_per_minute_per_method: u32,
    pub shutdown_grace: Duration,
}

impl ServerSettings {
    pub fn from_args(args: ServerArgs) -> anyhow::Result<Self> {
        if args.max_streams_per_tunnel == 0 {
            bail!("max_streams_per_tunnel must be greater than zero");
        }
        if args.max_request_body_bytes == 0 {
            bail!("max_request_body_bytes must be greater than zero");
        }
        if args.shutdown_grace_seconds == 0 {
            bail!("shutdown_grace_seconds must be greater than zero");
        }

        Ok(Self {
            listen: args.listen.parse().context("parse listen address")?,
            register_tokens: parse_csv_tokens(args.register_tokens),
            a2a_auth_file: args.a2a_auth_file.map(PathBuf::from),
            allow_open_registration: args.allow_open_registration,
            max_streams_per_tunnel: args.max_streams_per_tunnel,
            max_request_body_bytes: args.max_request_body_bytes,
            requests_per_minute_per_tunnel: args.requests_per_minute_per_tunnel,
            requests_per_minute_per_method: args.requests_per_minute_per_method,
            shutdown_grace: Duration::from_secs(args.shutdown_grace_seconds),
        })
    }
}

pub fn parse_csv_tokens(value: Option<String>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::ServerArgs;

    #[test]
    fn server_settings_validate_limits() {
        let args = ServerArgs {
            listen: "127.0.0.1:0".to_string(),
            register_tokens: Some("tok-1,tok-2".to_string()),
            a2a_auth_file: None,
            allow_open_registration: false,
            max_streams_per_tunnel: 0,
            max_request_body_bytes: 1024,
            requests_per_minute_per_tunnel: 60,
            requests_per_minute_per_method: 30,
            shutdown_grace_seconds: 15,
        };

        assert!(ServerSettings::from_args(args).is_err());
    }

    #[test]
    fn comma_tokens_are_trimmed() {
        let tokens = parse_csv_tokens(Some(" tok-1, ,tok-2 ".to_string()));
        assert_eq!(tokens, vec!["tok-1".to_string(), "tok-2".to_string()]);
    }
}
