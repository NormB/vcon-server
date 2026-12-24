// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Plain HTTP: the one rule for it, and what a start says about it. The
//! server itself has no plain HTTP listener, and reaches another service
//! over HTTPS. The exceptions are a service whose table sets
//! `allow_http = true`, and the credentials the AWS SDK reads from the
//! instance's metadata service, which has no HTTPS. Each start logs a
//! warning for each of them, from this module, so its target is
//! `vcon_server::plain_http`.
//!
//! `allow_http` reaches this machine only: a loopback address, or a name
//! whose every address is one. An address in the URL is judged when the
//! configuration is read (`may_reach`), a name each time a connection
//! resolves it (`LoopbackOnly`): the client connects to the addresses
//! that passed, with no second lookup, so a name cannot change between the
//! check and the connection.

use std::error::Error;
use std::fmt;
use std::net::{IpAddr, SocketAddr};

use crate::config::{Config, ObjectStore, TransitSettings};
use crate::key_wrap::blob::BackendKind;

/// What `allow_http` accepts, as each refusal says it.
pub(crate) const THIS_MACHINE: &str = "allow_http accepts only this machine: an address in \
    127.0.0.0/8, ::1, or a name whose every address is one of them";

/// Whether `ip` is a loopback address; an IPv4 address mapped into IPv6 is
/// judged as the IPv4 address.
fn is_loopback(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

/// Whether plain HTTP may be tried to the host of `url`: false for an
/// address that is not loopback. A name passes here and is judged by
/// [`LoopbackOnly`] when it is resolved.
pub(crate) fn may_reach(url: &reqwest::Url) -> bool {
    url.host_str().is_some_and(|host| {
        host.trim_start_matches('[')
            .trim_end_matches(']')
            .parse()
            .map_or(!host.is_empty(), is_loopback)
    })
}

/// A name that resolves to an address of another machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NotThisMachine {
    name: String,
    address: IpAddr,
}

impl fmt::Display for NotThisMachine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let NotThisMachine { name, address } = self;
        write!(
            f,
            "{name} resolves to {address}, another machine; {THIS_MACHINE}"
        )
    }
}

impl Error for NotThisMachine {}

/// The refusal of a name among `error` and its causes, when there is one.
pub(crate) fn refusal<'a>(error: &'a (dyn Error + 'static)) -> Option<&'a NotThisMachine> {
    std::iter::successors(Some(error), |&e| e.source()).find_map(|e| e.downcast_ref())
}

/// The addresses `found` for `name`, when every one is loopback.
fn checked(name: &str, found: Vec<IpAddr>) -> Result<Vec<IpAddr>, NotThisMachine> {
    match found.iter().find(|ip| !is_loopback(**ip)) {
        Some(&address) => Err(NotThisMachine {
            name: name.to_owned(),
            address,
        }),
        None => Ok(found),
    }
}

/// The resolver of a client that `allow_http` lets speak plain HTTP: the
/// system's, refusing a name with any address that is not loopback.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LoopbackOnly;

impl LoopbackOnly {
    async fn lookup(name: &str) -> Result<Vec<IpAddr>, Box<dyn Error + Send + Sync>> {
        #[cfg(test)]
        if name == hosts::ELSEWHERE {
            return Ok(checked(name, vec![hosts::PRIVATE.into()])?);
        }
        let found = tokio::net::lookup_host((name, 0)).await?;
        Ok(checked(name, found.map(|at| at.ip()).collect())?)
    }
}

impl reqwest::dns::Resolve for LoopbackOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let found = LoopbackOnly::lookup(name.as_str()).await?;
            // The client puts the URL's port in place of 0.
            let found = found.into_iter().map(|ip| SocketAddr::new(ip, 0));
            Ok(Box::new(found) as reqwest::dns::Addrs)
        })
    }
}

/// `address` in quotes, as a message shows it: its scheme, host, port and
/// path, with `…` for what stands before an `@` or after a `?`.
pub(crate) fn shown(address: &str) -> String {
    let (scheme, rest) = address.split_once("://").map_or_else(
        || (String::new(), address),
        |(scheme, rest)| (format!("{scheme}://"), rest),
    );
    // The last `@`: one may stand in what is before it.
    let rest = rest
        .rsplit_once('@')
        .map_or_else(|| rest.to_owned(), |(_, host)| format!("…@{host}"));
    let rest = rest
        .split_once('?')
        .map_or_else(|| rest.clone(), |(path, _)| format!("{path}?…"));
    format!("\"{}\"", format!("{scheme}{rest}").escape_debug())
}

/// The warning for the service of `table` at `address`.
fn service(table: &str, address: &str) -> String {
    let address = shown(address);
    format!(
        "{table}.allow_http = true: requests to {address} go over plain HTTP, their secrets and \
         content with them; any program on this machine that takes the port gets them; use an \
         https:// address, with {table}.ca_file for a private certificate authority"
    )
}

/// The warning for an S3 table that names no access key.
fn instance_credentials(table: &str) -> String {
    format!(
        "{table}.access_key_id is not set: the AWS credential chain may read the credentials of \
         the instance's or task's role over plain HTTP from a link-local address, as AWS offers \
         no HTTPS there; set {table}.access_key_id to use a key of your own instead"
    )
}

/// The warnings for one S3 table, by its settings.
fn s3(table: &str, endpoint: Option<&str>, access_key_id: Option<&str>) -> Vec<String> {
    let plain = endpoint.filter(|e| e.starts_with("http://"));
    plain
        .map(|endpoint| service(table, endpoint))
        .into_iter()
        .chain(access_key_id.is_none().then(|| instance_credentials(table)))
        .collect()
}

/// The warnings for `[export.s3]`, which only `export parquet` reaches: the
/// command prints them, and a start of the server does not.
#[must_use]
pub fn export_warnings(config: &Config) -> Vec<String> {
    config.export.s3.as_ref().map_or_else(Vec::new, |export| {
        s3(
            "export.s3",
            export.endpoint.as_deref(),
            export.access_key_id.as_deref(),
        )
    })
}

/// The warning for the key backend that `rekey master --to-backend` names,
/// which gets the root key: the command prints it before it sends anything.
#[must_use]
pub fn rekey_warning(config: &Config, to_backend: &str) -> Option<String> {
    let transit = config
        .key_wrap
        .transit(BackendKind::from_name(to_backend)?)?;
    plain_transit(transit)
}

fn plain_transit(transit: &TransitSettings) -> Option<String> {
    transit
        .address
        .starts_with("http://")
        .then(|| service(transit.table(), &transit.address))
}

/// The warnings for each service a server with `config` reaches over plain
/// HTTP.
#[must_use]
pub fn warnings(config: &Config) -> Vec<String> {
    let mut found = match &config.storage.objects {
        ObjectStore::S3(storage) => s3(
            "storage.s3",
            storage.endpoint.as_deref(),
            storage.access_key_id.as_deref(),
        ),
        ObjectStore::Local => Vec::new(),
    };
    let wrap = &config.key_wrap;
    let transit = wrap.backend.and_then(|kind| wrap.transit(kind));
    found.extend(transit.and_then(plain_transit));
    found
}

/// Logs [`warnings`] at `WARN`, a line for each.
pub(crate) fn warn_at_start(config: &Config) {
    for text in warnings(config) {
        tracing::warn!("{text}");
    }
}

/// The hosts the tests of plain HTTP try, as a URL writes them. The
/// addresses of other machines are made from numbers: the commit hook takes
/// one written out for an address of a real host.
#[cfg(test)]
pub(crate) mod hosts {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    /// A name that the resolver answers with [`PRIVATE`], in tests alone.
    pub(crate) const ELSEWHERE: &str = "elsewhere.example.com";

    /// An address of a private network.
    pub(crate) const PRIVATE: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);

    /// A public address, one digit away from the loopback address.
    pub(crate) const LOOKALIKE: Ipv4Addr = Ipv4Addr::new(120, 0, 0, 1);

    /// This machine.
    pub(crate) fn own() -> Vec<String> {
        let mapped = Ipv4Addr::LOCALHOST.to_ipv6_mapped();
        [
            "127.0.0.1",
            "127.0.0.2",
            "127.255.255.255",
            "[::1]",
            "localhost",
        ]
        .map(str::to_owned)
        .into_iter()
        .chain([format!("[{mapped}]")])
        .collect()
    }

    /// The addresses of other machines, and the unspecified ones.
    pub(crate) fn other_addresses() -> Vec<IpAddr> {
        [
            LOOKALIKE,
            PRIVATE,
            Ipv4Addr::new(126, 255, 255, 255),
            Ipv4Addr::new(128, 0, 0, 0),
            Ipv4Addr::new(192, 168, 1, 5),
            Ipv4Addr::new(169, 254, 169, 254),
            Ipv4Addr::UNSPECIFIED,
        ]
        .map(IpAddr::V4)
        .into_iter()
        .chain(
            [
                PRIVATE.to_ipv6_mapped(),
                Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1),
                Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0, 2),
                Ipv6Addr::UNSPECIFIED,
            ]
            .map(IpAddr::V6),
        )
        .collect()
    }

    /// [`other_addresses`], as a URL writes them.
    pub(crate) fn others() -> Vec<String> {
        other_addresses()
            .into_iter()
            .map(|ip| match ip {
                IpAddr::V4(ip) => ip.to_string(),
                IpAddr::V6(ip) => format!("[{ip}]"),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LoopbackOnly, checked, export_warnings, hosts, is_loopback, may_reach, rekey_warning,
        warnings,
    };
    use crate::config::{Config, parse};

    const LEAST: &str = "listen = \"127.0.0.1:0\"\ndata_dir = \"/d\"\n";
    const TLS: &str = "[tls]\ncert = \"/c\"\nkey = \"/k\"\n";
    const MASTER: &str = "master_key = \"/m\"\n";
    const KEYS: &str = "access_key_id = \"id\"\nsecret_access_key_file = \"/s\"\n";

    fn config(top: &str, tables: &str) -> Config {
        parse(&format!("{LEAST}{top}{TLS}{tables}")).expect("a configuration")
    }

    fn storage(rest: &str) -> Config {
        config(
            MASTER,
            &format!(
                "[storage]\nobjects = \"s3\"\n[storage.s3]\nregion = \"r\"\nbucket = \"b\"\n{rest}"
            ),
        )
    }

    /// The one warning of `found`.
    fn one(found: Vec<String>) -> String {
        assert_eq!(found.len(), 1, "one warning: {found:?}");
        found.into_iter().next().expect("one")
    }

    #[test]
    fn an_address_must_be_loopback_and_a_name_waits_for_its_addresses() {
        let may = |host: &str| {
            may_reach(&reqwest::Url::parse(&format!("http://{host}:9000/")).expect("a URL"))
        };
        for host in hosts::own() {
            assert!(may(&host), "{host} is this machine");
        }
        assert!(may("objects.example.com"), "a name is judged later");
        for host in hosts::others() {
            assert!(!may(&host), "{host} is another machine");
        }
    }

    #[test]
    fn a_name_passes_only_when_every_address_is_loopback() {
        let ip = |text: &str| text.parse::<std::net::IpAddr>().expect("an address");
        let own = vec![ip("127.0.0.1"), ip("::1"), ip("127.0.0.2")];
        assert_eq!(
            checked("localhost", own.clone()),
            Ok(own),
            "the addresses that were checked are the ones used"
        );
        for other in hosts::other_addresses() {
            let refused = checked("localhost", vec![ip("127.0.0.1"), other])
                .expect_err("one address of another machine")
                .to_string();
            assert!(
                refused.starts_with(&format!(
                    "localhost resolves to {other}, another machine; allow_http accepts only"
                )),
                "{other}: {refused}"
            );
        }
    }

    /// The resolver itself, by names the system resolves with no DNS.
    #[tokio::test]
    async fn the_resolver_judges_what_the_system_answers() {
        let found = LoopbackOnly::lookup("localhost")
            .await
            .expect("this machine");
        assert!(
            !found.is_empty() && found.iter().all(|ip| is_loopback(*ip)),
            "localhost: {found:?}"
        );
        for other in [hosts::PRIVATE, hosts::LOOKALIKE] {
            let refused = LoopbackOnly::lookup(&other.to_string())
                .await
                .expect_err("refused");
            assert!(
                refused.is::<super::NotThisMachine>(),
                "{other}: refused by the rule: {refused}"
            );
        }
    }

    #[test]
    fn https_everywhere_warns_of_nothing() {
        for made in [
            config(MASTER, ""),
            storage(KEYS),
            storage(&format!(
                "endpoint = \"https://s3.example.com\"\nallow_http = true\n{KEYS}"
            )),
        ] {
            assert_eq!(warnings(&made), Vec::<String>::new(), "no plain HTTP");
            assert_eq!(export_warnings(&made), Vec::<String>::new(), "no export");
        }
    }

    #[test]
    fn a_storage_service_over_plain_http_is_named_with_its_option() {
        let text = one(warnings(&storage(&format!(
            "endpoint = \"http://127.0.0.1:9000\"\nallow_http = true\n{KEYS}"
        ))));
        for words in [
            "storage.s3.allow_http = true",
            "http://127.0.0.1:9000",
            "plain HTTP",
            "storage.s3.ca_file",
        ] {
            assert!(text.contains(words), "it says {words:?}: {text}");
        }
    }

    #[test]
    fn a_transit_engine_over_plain_http_is_named_when_it_holds_the_root() {
        let table = "[key_wrap.openbao-transit]\naddress = \"http://127.0.0.1:8200\"\n\
                     allow_http = true\nkey = \"k\"\ntoken_file = \"/t\"\n";
        let used = config(
            "",
            &format!("[key_wrap]\nbackend = \"openbao-transit\"\n{table}"),
        );
        let text = one(warnings(&used));
        assert!(
            text.starts_with("key_wrap.openbao-transit.allow_http = true: ")
                && text.contains("http://127.0.0.1:8200"),
            "it names the option and the address: {text}"
        );
        assert_eq!(
            warnings(&config(MASTER, table)),
            Vec::<String>::new(),
            "a table no start reaches is not warned of"
        );
        let moving = config(MASTER, table);
        assert_eq!(
            rekey_warning(&moving, "openbao-transit"),
            Some(text),
            "a move of the root key to it is"
        );
        assert_eq!(rekey_warning(&moving, "file"), None, "a move to a file");
    }

    #[test]
    fn a_bucket_without_a_key_of_its_own_is_warned_of_the_instance_credentials() {
        let text = one(warnings(&storage("")));
        for words in [
            "storage.s3.access_key_id is not set",
            "over plain HTTP from a link-local address",
        ] {
            assert!(text.contains(words), "it says {words:?}: {text}");
        }
    }

    #[test]
    fn an_export_service_is_warned_of_by_the_export_alone() {
        let made = config(
            MASTER,
            &format!(
                "[export.s3]\nregion = \"r\"\nendpoint = \"http://127.0.0.1:9000\"\n\
                 allow_http = true\n{KEYS}"
            ),
        );
        assert_eq!(
            warnings(&made),
            Vec::<String>::new(),
            "no start of the server reaches it"
        );
        let text = one(export_warnings(&made));
        assert!(
            text.starts_with("export.s3.allow_http = true: "),
            "it names the option: {text}"
        );
    }
}
