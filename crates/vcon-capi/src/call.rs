// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The vCon of a finished call: its parties, one session, and a dialog when
//! the call was recorded or not answered.

use std::borrow::Cow;

use time::OffsetDateTime;
use vcon::rules::Kind;
use vcon::write::{
    Channel, Content, ContentHash, Date, Dialog, Disposition, Duration, Parties, PartyIndex,
    Session, Vcon, WriteError,
};

use crate::VCON_BAD_CALL;
use crate::border::{Failure, internal};

/// The duration of a call that was not answered.
const NOT_ANSWERED: i64 = -1;

#[derive(Debug)]
pub(crate) struct Party<'a> {
    pub(crate) sip: Option<&'a str>,
    pub(crate) tel: Option<&'a str>,
    pub(crate) name: Option<&'a str>,
}

/// A `vcon_call`, its pointers read.
#[derive(Debug)]
pub(crate) struct Call<'a> {
    pub(crate) uuid: Option<&'a str>,
    pub(crate) created_ms: i64,
    pub(crate) start_ms: i64,
    pub(crate) duration_ms: i64,
    pub(crate) parties: Vec<Party<'a>>,
    pub(crate) subject: Option<&'a str>,
    pub(crate) disposition: Option<&'a str>,
    pub(crate) recording_url: Option<&'a str>,
    pub(crate) recording_type: Option<&'a str>,
    pub(crate) recording_sha512: Option<&'a [u8]>,
    pub(crate) gzip: bool,
}

/// A value of the call is wrong. `at` is the place it would have in the vCon.
fn wrong(kind: Kind, at: impl Into<String>, text: impl Into<Cow<'static, str>>) -> Failure {
    Failure {
        result: VCON_BAD_CALL,
        kind: kind.slug(),
        rule: "",
        at: at.into(),
        text: text.into(),
    }
}

/// Writes the vCon of `call`.
pub(crate) fn build(call: &Call<'_>) -> Result<Vec<u8>, Failure> {
    let uuid = call
        .uuid
        .ok_or_else(|| wrong(Kind::MissingUuid, "/uuid", "uuid is not given"))?;
    let uuid = vcon::parse_uuid(uuid)
        .ok_or_else(|| wrong(Kind::BadUuid, "/uuid", Kind::BadUuid.title()))?;
    let mut vcon = Vcon::new(uuid, date(call.created_ms, "created_ms", "/created_at")?);
    let start = date(call.start_ms, "start_ms", "/sessions/0/start")?;
    if let Some(subject) = call.subject {
        vcon.set_subject(subject);
    }
    let parties = add_parties(&mut vcon, &call.parties)?;

    let mut session = Session::new().start(start.clone()).parties(parties.clone());
    let answered = call.duration_ms != NOT_ANSWERED;
    if answered {
        session = session.duration(duration(call.duration_ms)?);
    }
    let dialog = if answered {
        recording(call)?
    } else {
        Some(unanswered(call)?)
    };
    if let Some(dialog) = dialog {
        // One entry for each party reads right both ways: as the two channels
        // of a stereo recording and as the parties mixed in a single one.
        let parties = parties.into_iter().map(Channel::One).collect();
        let dialog = dialog.start(start).parties(Parties::Channels(parties));
        session = session.dialog(vec![vcon.add_dialog(dialog)]);
    }
    vcon.add_session(session);

    let written = if call.gzip {
        vcon.to_gzip()
    } else {
        vcon.to_json()
    };
    written.map_err(|error| match error {
        WriteError::BadContent { .. } => wrong(
            Kind::Content,
            "/dialog/0/url",
            "recording_url is not an https URL",
        ),
        WriteError::BadMediatype { .. } => wrong(
            Kind::Mediatype,
            "/dialog/0/mediatype",
            "recording_type is not a type, a slash and a subtype",
        ),
        other => internal(format!("the vCon was not written: {other}")),
    })
}

fn add_parties(vcon: &mut Vcon, parties: &[Party<'_>]) -> Result<Vec<PartyIndex>, Failure> {
    if parties.is_empty() {
        return Err(wrong(Kind::Party, "/parties", "the call has no party"));
    }
    let mut added = Vec::with_capacity(parties.len());
    for (i, given) in parties.iter().enumerate() {
        if given.sip.or(given.tel).or(given.name).is_none() {
            return Err(wrong(
                Kind::Party,
                format!("/parties/{i}"),
                "a party has no sip, no tel and no name",
            ));
        }
        let mut party = vcon::write::Party::new();
        if let Some(sip) = given.sip {
            party = party.sip(sip);
        }
        if let Some(tel) = given.tel {
            party = party.tel(tel);
        }
        if let Some(name) = given.name {
            party = party.name(name);
        }
        added.push(vcon.add_party(party));
    }
    Ok(added)
}

/// The dialog of a call that was not answered: why it was not.
fn unanswered(call: &Call<'_>) -> Result<Dialog, Failure> {
    const AT: &str = "/dialog/0/disposition";
    if call.recording_url.is_some() {
        return Err(wrong(
            Kind::Dialog,
            "/dialog/0/url",
            "a call that was not answered has no recording",
        ));
    }
    no_details_without_url(call)?;
    let given = call.disposition.ok_or_else(|| {
        wrong(
            Kind::Dialog,
            AT,
            "a call that was not answered needs a disposition",
        )
    })?;
    Disposition::from_token(given)
        .map(Dialog::incomplete)
        .ok_or_else(|| {
            wrong(
                Kind::Dialog,
                AT,
                "disposition is not no-answer, congestion, failed, busy, hung-up or \
                 voicemail-no-message",
            )
        })
}

/// The dialog of an answered call, when it was recorded.
fn recording(call: &Call<'_>) -> Result<Option<Dialog>, Failure> {
    if call.disposition.is_some() {
        return Err(wrong(
            Kind::Dialog,
            "/dialog/0/disposition",
            "an answered call has no disposition",
        ));
    }
    let Some(url) = call.recording_url else {
        no_details_without_url(call)?;
        return Ok(None);
    };
    let hash = call
        .recording_sha512
        .filter(|digest| digest.len() == 64)
        .and_then(|digest| ContentHash::try_new("sha512", digest).ok())
        .ok_or_else(|| {
            wrong(
                Kind::Content,
                "/dialog/0/content_hash",
                "recording_sha512 is not the 64 bytes that recording_url needs",
            )
        })?;
    let mut dialog = Dialog::recording(Content::External {
        url: url.to_owned(),
        hashes: vec![hash],
    });
    if let Some(mediatype) = call.recording_type {
        dialog = dialog.mediatype(mediatype);
    }
    Ok(Some(dialog))
}

/// The type or the hash of a recording that is nowhere is a mistake.
fn no_details_without_url(call: &Call<'_>) -> Result<(), Failure> {
    if call.recording_type.is_none() && call.recording_sha512.is_none() {
        return Ok(());
    }
    Err(wrong(
        Kind::Content,
        "/dialog/0/url",
        "recording_type and recording_sha512 need a recording_url",
    ))
}

/// The time `ms`, after 1970: 0 is what a zeroed structure holds.
fn date(ms: i64, name: &str, at: &'static str) -> Result<Date, Failure> {
    if ms <= 0 {
        return Err(wrong(Kind::Date, at, format!("{name} is not given")));
    }
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .ok()
        .and_then(|time| Date::try_from(time).ok())
        .ok_or_else(|| wrong(Kind::Date, at, format!("{name} is after the year 9999")))
}

/// `ms` in seconds, with a fraction only when there is one.
fn duration(ms: i64) -> Result<Duration, Failure> {
    let seconds = match u64::try_from(ms) {
        Ok(ms) if ms % 1000 == 0 => Duration::try_from_secs(ms / 1000),
        Ok(ms) => Duration::try_from_secs_f64(ms as f64 / 1000.0),
        Err(_) => Err(WriteError::BadDuration),
    };
    seconds.map_err(|_| {
        wrong(
            Kind::Session,
            "/sessions/0/duration",
            "duration_ms is neither -1 nor a length of time",
        )
    })
}
