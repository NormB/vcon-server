// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The requests a client makes, and what comes back.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use ureq::http::HeaderName;
use ureq::http::header::CONTENT_TYPE;
use uuid::Uuid;

use crate::check::{Checked, Warning, identify, media_type};
use crate::http::{Http, Request, base, is_version};
use crate::{ClientFile, Error, Key, Options};

/// The header that states what a vCon is read for.
const PURPOSE: HeaderName = HeaderName::from_static("purpose");

/// A connection to one vcon-server with one key. Each call waits in the
/// calling thread until its answer is there.
#[derive(Debug)]
pub struct Client {
    http: Http,
    max_inflated: u64,
}

/// A vCon that the server holds.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Stored {
    /// Its uuid. `None` when the server held it already and this version of
    /// the library cannot read where the uuid is.
    pub uuid: Option<Uuid>,
    /// The id the server gave these bytes: random, not made from them.
    pub version: String,
    /// False when the server held the same bytes already.
    pub new: bool,
    /// What the vCon's draft asks with SHOULD and the vCon leaves out.
    pub warnings: Vec<Warning>,
}

/// A vCon as the server returned it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Fetched {
    /// Its bytes, as they were sent to the server.
    pub bytes: Vec<u8>,
    /// Whether they are gzipped.
    pub gzip: bool,
    /// Its current version.
    pub version: String,
}

/// Which vCons to list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Filter {
    /// Only those first stored at this RFC 3339 time or later.
    pub since: Option<String>,
    /// Only those first stored before this RFC 3339 time.
    pub until: Option<String>,
    /// What they are listed for, one word. A tenant that requires consent
    /// refuses a list without it, and lists only vCons whose consent record
    /// allows it.
    pub purpose: Option<String>,
}

/// One vCon of a list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct Entry {
    /// Its uuid.
    pub uuid: Uuid,
    /// Its current version.
    pub version: String,
    /// When its uuid was first stored.
    pub stored_at: String,
    /// When its current version was stored.
    pub updated_at: String,
}

/// One page of a list, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct Page {
    /// Its vCons.
    pub vcons: Vec<Entry>,
    /// The cursor of the next page; `None` on the last.
    pub next: Option<String>,
}

/// The vCons of a list, one after the other. It asks for a page when it
/// needs one, and ends after the first error.
#[derive(Debug)]
pub struct List<'a> {
    client: &'a Client,
    filter: Filter,
    page: std::vec::IntoIter<Entry>,
    /// The cursor of the next page; `None` when there is none.
    next: Option<Option<String>>,
}

/// Bytes compared with what the server returns for their uuid.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Verified {
    /// What the bytes on this side are.
    pub local: Checked,
    /// Whether the server returned the very same bytes. This does not say
    /// who made the vCon: no signature is verified.
    pub same: bool,
    /// The current version on the server.
    pub version: String,
    /// The SHA-256 of what the server returned.
    pub remote_sha256: [u8; 32],
}

impl Client {
    /// A client of the server at `url`, `https://host:port`. Nothing is
    /// sent.
    ///
    /// # Errors
    ///
    /// [`Error::Settings`] for another URL, or authorities that cannot be
    /// used.
    pub fn new(url: &str, key: &Key, options: &Options) -> Result<Client, Error> {
        Ok(Client {
            http: Http::new(url, key, options)?,
            max_inflated: options.max_inflated,
        })
    }

    /// A client with the settings of a client file.
    ///
    /// # Errors
    ///
    /// [`Error::Settings`] when the key or the authorities cannot be read,
    /// too.
    pub fn from_file(file: &ClientFile) -> Result<Client, Error> {
        base(&file.url)?;
        let key = Key::from_file(&file.key_file)?;
        Client::new(&file.url, &key, &Options::from_file(file)?)
    }

    /// Has `tell` called once for each request that is repeated, before the
    /// first wait.
    #[cfg(feature = "cli")]
    pub(crate) fn on_repeat(&mut self, tell: fn(&Error, std::time::Duration)) {
        self.http.on_repeat = Some(tell);
    }

    /// The server's address.
    #[must_use]
    pub fn url(&self) -> &str {
        self.http.base()
    }

    /// Sends a vCon to be stored, byte for byte, plain or gzipped.
    ///
    /// The same bytes can be sent again at any time: the server then
    /// answers with the version it has and stores nothing.
    ///
    /// # Errors
    ///
    /// Any [`Error`] but [`Error::Settings`] and [`Error::NotAVcon`]. After
    /// [`Error::NoAnswer`] the vCon may be stored.
    pub fn store(&self, vcon: &[u8]) -> Result<Stored, Error> {
        #[derive(Deserialize)]
        struct Warned {
            warnings: Vec<Value>,
        }
        let request = Request {
            path: "/vcons",
            headers: &[(CONTENT_TYPE, media_type(vcon))],
            body: Some(vcon),
            ..Request::default()
        };
        let send = || self.http.send(&request, &[200, 201]);
        // Of two sendings that race, a server up to 0.6.5 refuses the one
        // that loses without comparing the bytes. The other may be the first try of
        // this very call, whose answer was lost. It is stored by now, so
        // the server tells the same bytes from others when asked again.
        let answer = send().or_else(|error| match error {
            Error::Refused(problem) if problem.name() == "conflict" => send(),
            error => Err(error),
        })?;
        let new = answer.status == 201;
        let uuid = if new {
            let uuid = answer
                .location()
                .strip_prefix("/vcons/")
                .and_then(vcon::parse_uuid)
                .ok_or_else(|| Error::Protocol("it names no uuid".to_owned()))?;
            Some(uuid)
        } else {
            identify(vcon, self.max_inflated)
                .ok()
                .map(|found| found.uuid)
        };
        let warnings = if answer.body.is_empty() {
            Vec::new()
        } else {
            json::<Warned>(&answer.body)?.warnings
        };
        Ok(Stored {
            uuid,
            version: answer.version()?,
            new,
            warnings: warnings.into_iter().map(Warning::of).collect(),
        })
    }

    /// Reads a vCon as it was stored. `purpose` states what for, which a
    /// tenant that requires consent asks for.
    ///
    /// # Errors
    ///
    /// Any [`Error`] but [`Error::Settings`] and [`Error::NotAVcon`].
    pub fn get(&self, uuid: Uuid, purpose: Option<&str>) -> Result<Fetched, Error> {
        let answer = self.read(uuid, purpose, &[])?;
        let gzip = match answer.content_type() {
            "application/vcon" => false,
            "application/vcon+gzip" => true,
            _ => return Err(Error::Protocol("it is no vCon".to_owned())),
        };
        Ok(Fetched {
            version: answer.version()?,
            gzip,
            bytes: answer.body,
        })
    }

    /// Reads the masked view of a vCon: what it holds, with no name, number
    /// or content. It is not the vCon, and nothing can be compared with it.
    ///
    /// # Errors
    ///
    /// Any [`Error`] but [`Error::Settings`] and [`Error::NotAVcon`].
    pub fn masked(&self, uuid: Uuid, purpose: Option<&str>) -> Result<Value, Error> {
        let answer = self.read(uuid, purpose, &[("view", "masked")])?;
        // A server older than the view sends the whole vCon.
        if answer.content_type() != "application/json" {
            return Err(Error::Protocol(
                "it is no masked view; the server is older than 0.4.7".to_owned(),
            ));
        }
        json(&answer.body)
    }

    fn read(
        &self,
        uuid: Uuid,
        purpose: Option<&str>,
        query: &[(&str, &str)],
    ) -> Result<crate::http::Answer, Error> {
        let headers = purpose.map(|purpose| (PURPOSE, purpose));
        self.http.send(
            &Request {
                path: &format!("/vcons/{uuid}"),
                query,
                headers: headers.as_slice(),
                ..Request::default()
            },
            &[200],
        )
    }

    /// Reads one page of at most `limit` vCons (1 to 1000), from `cursor`
    /// or from the newest.
    ///
    /// # Errors
    ///
    /// Any [`Error`] but [`Error::Settings`] and [`Error::NotAVcon`].
    pub fn page(&self, filter: &Filter, limit: u16, cursor: Option<&str>) -> Result<Page, Error> {
        let limit = limit.to_string();
        let query: Vec<(&str, &str)> = [
            ("limit", Some(limit.as_str())),
            ("since", filter.since.as_deref()),
            ("until", filter.until.as_deref()),
            ("cursor", cursor),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)))
        .collect();
        let headers = filter.purpose.as_deref().map(|purpose| (PURPOSE, purpose));
        let request = Request {
            path: "/vcons",
            query: &query,
            headers: headers.as_slice(),
            ..Request::default()
        };
        let page: Page = json(&self.http.send(&request, &[200])?.body)?;
        if page.vcons.iter().all(|entry| is_version(&entry.version)) {
            Ok(page)
        } else {
            Err(Error::Protocol("it lists no versions".to_owned()))
        }
    }

    /// The vCons of the key's tenant, newest first, page after page.
    #[must_use]
    pub fn list(&self, filter: Filter) -> List<'_> {
        List {
            client: self,
            filter,
            page: Vec::new().into_iter(),
            next: Some(None),
        }
    }

    /// The id of the key's tenant; `None` for an operator's key.
    ///
    /// # Errors
    ///
    /// Any [`Error`] but [`Error::Settings`] and [`Error::NotAVcon`].
    pub fn tenant(&self) -> Result<Option<String>, Error> {
        #[derive(Deserialize)]
        struct Info {
            tenant: Option<String>,
        }
        let request = Request {
            path: "/key",
            ..Request::default()
        };
        json::<Info>(&self.http.send(&request, &[200])?.body).map(|info| info.tenant)
    }

    /// Reads the vCon that `vcon` is from the server, and compares the two
    /// byte for byte.
    ///
    /// # Errors
    ///
    /// Any [`Error`] but [`Error::Settings`]. A uuid that the server does
    /// not hold is an [`Error::Refused`] with the status 404 or 410.
    pub fn verify(&self, vcon: &[u8], purpose: Option<&str>) -> Result<Verified, Error> {
        let local = identify(vcon, self.max_inflated).map_err(Error::NotAVcon)?;
        let remote = self.get(local.uuid, purpose)?;
        Ok(Verified {
            local,
            same: remote.bytes == vcon,
            version: remote.version,
            remote_sha256: crate::journal::digest(&remote.bytes),
        })
    }
}

impl Iterator for List<'_> {
    type Item = Result<Entry, Error>;

    fn next(&mut self) -> Option<Result<Entry, Error>> {
        loop {
            if let Some(entry) = self.page.next() {
                return Some(Ok(entry));
            }
            let cursor = self.next.take()?;
            match self.client.page(&self.filter, 1000, cursor.as_deref()) {
                Ok(page) => {
                    self.page = page.vcons.into_iter();
                    self.next = page.next.map(Some);
                }
                Err(error) => return Some(Err(error)),
            }
        }
    }
}

fn json<T: DeserializeOwned>(body: &[u8]) -> Result<T, Error> {
    serde_json::from_slice(body)
        .map_err(|_| Error::Protocol("its JSON is not what was asked for".to_owned()))
}
