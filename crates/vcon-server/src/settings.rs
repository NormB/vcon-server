// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A tenant's settings: the fixed list of names a tenant administrator may
//! set, what each may hold, and what each is while unset.
//!
//! This is the one list of names. The registry keeps a row for each
//! setting that was set (`tenant_setting`: tenant, name, value as
//! [`Value::text`] writes it); a name with no row has its default. A row
//! whose name or value this list does not read is damage, not a default.
//!
//! The names are `masking.<role>` for each tenant role (whether the
//! console masks personal data for a user holding the role; on while
//! unset), `session.idle_seconds` and `session.absolute_seconds` (how
//! long a session lasts without a request, and at most), each within the
//! bounds this file states, with the idle limit never above the absolute
//! one, `consent_required` (whether a read of a vCon needs a consent
//! record and a purpose; off while unset), and `analysis_sources` (`off`
//! while unset, or `require`: whether storing a vCon needs each insight to
//! name its dialog and vendor), `live_retention` (`off` while unset, or
//! a period such as `7y`, `18m` or `90d`: how long a live vCon lives
//! without a renewal), `voice_metadata` (`off` while unset, or
//! `require`: whether storing a vCon needs each audio recording to name its
//! codec and sampling rate), and `encrypted_vcons` (`auto` while unset, or
//! `accept` or `refuse`: whether an encrypted vCon, which the server cannot
//! read, is stored; `auto` stores one only while no check in force would
//! have to read it), `unversioned_vcons` (`refuse` while unset, or
//! `accept`: whether a vCon with no `vcon` member is stored when it keeps
//! the rules of draft -05 or -04) and `unlisted_members` (`refuse` while
//! unset, or `accept`: whether a 0.5.0 vCon with a member no draft defines
//! is stored while its `extensions` lists no extension, or the member's
//! name breaks the draft's naming rules), and `url_fetch` (`off` while
//! unset, or `require`: whether storing a vCon fetches each file it refers
//! to by `url` and refuses the vCon unless the file is fetched and keeps
//! the rules of its draft).

use std::fmt;
use std::ops::RangeInclusive;

use crate::retention::Retention;
use crate::roles::{Role, Roles};

/// The bounds of `session.idle_seconds`: one minute to 15 minutes, which
/// is also what an unset limit is.
pub const IDLE_SECONDS: RangeInclusive<u32> = 60..=900;

/// The bounds of `session.absolute_seconds`: 5 minutes to 8 hours, which
/// is also what an unset limit is.
pub const ABSOLUTE_SECONDS: RangeInclusive<u32> = 300..=28_800;

/// The name of a setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Name {
    /// Whether the console masks personal data for a user holding this
    /// tenant role. The operator role has no setting: [`Name::ALL`] and
    /// [`Name::parse`] never give it, and it reads as masked.
    Masking(Role),
    /// Seconds a session lasts without a request.
    SessionIdle,
    /// Seconds a session lasts at most.
    SessionAbsolute,
    /// Whether a read of a vCon needs a consent record and a `Purpose`
    /// header that the record allows (src/consent.rs, `decide`). A flag,
    /// off while unset.
    ConsentRequired,
    /// Whether storing a vCon needs each `analysis` entry to name the
    /// dialogs it came from and its vendor (`api::check_sources`). A
    /// [`Rule`], `off` while unset.
    AnalysisSources,
    /// How long a live vCon lives without a renewal: the purge sweep
    /// expires one older than this (`store::expire`). A
    /// [`LiveRetention`], `off` while unset.
    LiveRetention,
    /// Whether storing a vCon needs each audio `recording` dialog to carry
    /// the `voice_signal` entry with a codec and a sampling rate
    /// (`api::check_stored`). A [`Rule`], `off` while unset.
    VoiceMetadata,
    /// Whether an encrypted (JWE) vCon is stored (`api::check_stored`). The
    /// server cannot read one, so none of its checks of a vCon's content
    /// applies to it. An [`EncryptedVcons`], `auto` while unset.
    EncryptedVcons,
    /// Whether a vCon with no `vcon` member is stored, when it keeps the
    /// rules of either draft (`vcon::rules::Allow::unversioned`). An
    /// [`Admit`], `refuse` while unset.
    UnversionedVcons,
    /// Whether a 0.5.0 vCon with a member no draft defines is stored while
    /// `extensions` lists no extension, whatever the member's name
    /// (`vcon::rules::Allow::unlisted_members`). An [`Admit`], `refuse`
    /// while unset.
    UnlistedMembers,
    /// Whether storing a vCon fetches each file it refers to by `url`, as
    /// the server's `[url_fetch]` table allows, and holds it to the rules
    /// only the file can judge (`api::check_stored`, `vcon::external`). A
    /// [`Rule`], `off` while unset.
    UrlFetch,
}

/// What `unversioned_vcons` and `unlisted_members` hold: whether a vCon
/// that breaks the rule the setting names is refused, as the draft asks,
/// or taken with a warning, for producers written before the rule was
/// checked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Admit {
    /// The vCon is refused.
    #[default]
    Refuse,
    /// The vCon is stored, with a warning.
    Accept,
}

impl Admit {
    /// The value as a body, an answer and a stored row write it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Admit::Refuse => "refuse",
            Admit::Accept => "accept",
        }
    }

    /// The value written exactly as `text`.
    fn parse(text: &str) -> Option<Admit> {
        [Admit::Refuse, Admit::Accept]
            .into_iter()
            .find(|value| value.as_str() == text)
    }

    /// Whether the vCon is taken.
    #[must_use]
    pub fn accepts(self) -> bool {
        self == Admit::Accept
    }
}

/// What `live_retention` holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LiveRetention {
    /// No live vCon expires.
    #[default]
    Off,
    /// A live vCon expires one `period` after the latest of its current
    /// version's store time, its last renewal and `since`.
    After {
        /// How long a live vCon lives, counted as a retention period is.
        period: Retention,
        /// When the period was set or last changed, nanoseconds since the
        /// epoch by the registry's clock. None in a change not yet made:
        /// [`Settings::stamped`] puts the time of the write in it.
        since: Option<i64>,
    },
}

impl LiveRetention {
    /// The value as a body and an answer write it: `off`, or the period.
    /// The time it was set is not part of it.
    #[must_use]
    fn shown(self) -> String {
        match self {
            LiveRetention::Off => "off".to_owned(),
            LiveRetention::After { period, .. } => period.to_string(),
        }
    }

    /// The value as the registry's row writes it: `off`, or the period, `@`
    /// and the time it was set.
    fn row(self) -> String {
        match self {
            LiveRetention::After {
                period,
                since: Some(since),
            } => format!("{period}@{since}"),
            _ => self.shown(),
        }
    }

    /// The value a body writes: `off` or a period that is not zero, with
    /// the time it was set not yet known. A period of zero would expire
    /// every vCon at the next sweep, which no setting can ask for.
    fn written(text: &str) -> Option<LiveRetention> {
        if text == "off" {
            return Some(LiveRetention::Off);
        }
        let period = Retention::parse(text)?;
        let zero = matches!(
            period,
            Retention::Years(0) | Retention::Months(0) | Retention::Days(0)
        );
        (!zero).then_some(LiveRetention::After {
            period,
            since: None,
        })
    }

    /// The value a stored row holds: [`LiveRetention::row`] read back.
    fn stored(text: &str) -> Option<LiveRetention> {
        if text == "off" {
            return Some(LiveRetention::Off);
        }
        let (period, since) = text.split_once('@')?;
        let LiveRetention::After { period, .. } = LiveRetention::written(period)? else {
            return None;
        };
        let leading_zero = since.len() > 1 && since.starts_with('0');
        if leading_zero || !since.bytes().all(|d| d.is_ascii_digit()) {
            return None;
        }
        Some(LiveRetention::After {
            period,
            since: Some(since.parse().ok()?),
        })
    }
}

/// What `analysis_sources`, `voice_metadata` and `url_fetch` hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Rule {
    /// No check of what is stored.
    #[default]
    Off,
    /// A vCon that fails the check is refused.
    Require,
}

impl Rule {
    /// The value as a body, an answer and a stored row write it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Rule::Off => "off",
            Rule::Require => "require",
        }
    }

    /// The value written exactly as `text`.
    fn parse(text: &str) -> Option<Rule> {
        [Rule::Off, Rule::Require]
            .into_iter()
            .find(|rule| rule.as_str() == text)
    }
}

/// What `encrypted_vcons` holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EncryptedVcons {
    /// An encrypted vCon is stored as received unless a check in force
    /// would have to read it (`analysis_sources` or `voice_metadata` at
    /// `require`, or the server's `signatures.require`): then it is
    /// refused, since storing it would break what that check promises.
    #[default]
    Auto,
    /// An encrypted vCon is stored as received, its content unchecked,
    /// whatever checks are in force: the tenant has said so.
    Accept,
    /// An encrypted vCon is refused.
    Refuse,
}

impl EncryptedVcons {
    /// The value as a body, an answer and a stored row write it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            EncryptedVcons::Auto => "auto",
            EncryptedVcons::Accept => "accept",
            EncryptedVcons::Refuse => "refuse",
        }
    }

    /// The value written exactly as `text`.
    fn parse(text: &str) -> Option<EncryptedVcons> {
        [
            EncryptedVcons::Auto,
            EncryptedVcons::Accept,
            EncryptedVcons::Refuse,
        ]
        .into_iter()
        .find(|value| value.as_str() == text)
    }

    /// Whether an encrypted vCon is stored, given whether a check in force
    /// would have to read it (`unchecked`).
    #[must_use]
    pub fn stores(self, unchecked: bool) -> bool {
        match self {
            EncryptedVcons::Auto => !unchecked,
            EncryptedVcons::Accept => true,
            EncryptedVcons::Refuse => false,
        }
    }
}

/// What a setting holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    /// A masking name's value: true while the console masks.
    Flag(bool),
    /// A limit's value.
    Seconds(u32),
    /// The value of `analysis_sources`, `voice_metadata` and `url_fetch`.
    Rule(Rule),
    /// `live_retention`'s value.
    Live(LiveRetention),
    /// `encrypted_vcons`'s value.
    Encrypted(EncryptedVcons),
    /// The value of `unversioned_vcons` and of `unlisted_members`.
    Admit(Admit),
}

/// Why a change to the settings was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingError {
    /// A name outside [`Name::ALL`].
    UnknownName,
    /// A value that is not a flag for a masking name, a whole number for a
    /// limit, `off` or `require` for `analysis_sources`, `voice_metadata` or
    /// `url_fetch`,
    /// `auto`, `accept` or `refuse` for `encrypted_vcons`, `refuse` or
    /// `accept` for `unversioned_vcons` or `unlisted_members`, or a change
    /// that is not an object of names.
    BadValue,
    /// A limit outside [`IDLE_SECONDS`] or [`ABSOLUTE_SECONDS`].
    OutOfBounds,
    /// The change would leave the idle limit above the absolute one.
    IdleOverAbsolute,
}

impl fmt::Display for SettingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SettingError::UnknownName => "a name is not a setting",
            SettingError::BadValue => "a value is not of its setting's kind",
            SettingError::OutOfBounds => "a limit is outside its bounds",
            SettingError::IdleOverAbsolute => "the idle limit is above the absolute limit",
        })
    }
}

/// One name of a change with the value to store for it, or None to remove
/// its row, which puts the name back to its default.
pub type Change = (Name, Option<Value>);

impl Name {
    /// Every name, in the order a reader sees them.
    pub const ALL: [Name; 16] = [
        Name::Masking(Role::Reader),
        Name::Masking(Role::Producer),
        Name::Masking(Role::Records),
        Name::Masking(Role::Legal),
        Name::Masking(Role::Auditor),
        Name::Masking(Role::TenantAdmin),
        Name::SessionIdle,
        Name::SessionAbsolute,
        Name::ConsentRequired,
        Name::AnalysisSources,
        Name::LiveRetention,
        Name::VoiceMetadata,
        Name::EncryptedVcons,
        Name::UnversionedVcons,
        Name::UnlistedMembers,
        Name::UrlFetch,
    ];

    /// The name as the registry, a body and an answer write it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Name::Masking(Role::Reader) => "masking.reader",
            Name::Masking(Role::Producer) => "masking.producer",
            Name::Masking(Role::Records) => "masking.records",
            Name::Masking(Role::Legal) => "masking.legal",
            Name::Masking(Role::Auditor) => "masking.auditor",
            Name::Masking(Role::TenantAdmin) => "masking.tenant-admin",
            Name::Masking(Role::Operator) => "masking.operator",
            Name::SessionIdle => "session.idle_seconds",
            Name::SessionAbsolute => "session.absolute_seconds",
            Name::ConsentRequired => "consent_required",
            Name::AnalysisSources => "analysis_sources",
            Name::LiveRetention => "live_retention",
            Name::VoiceMetadata => "voice_metadata",
            Name::EncryptedVcons => "encrypted_vcons",
            Name::UnversionedVcons => "unversioned_vcons",
            Name::UnlistedMembers => "unlisted_members",
            Name::UrlFetch => "url_fetch",
        }
    }

    /// Whether the name holds a [`Rule`].
    fn rules(self) -> bool {
        matches!(
            self,
            Name::AnalysisSources | Name::VoiceMetadata | Name::UrlFetch
        )
    }

    /// Whether the name holds an [`Admit`].
    fn admits(self) -> bool {
        matches!(self, Name::UnversionedVcons | Name::UnlistedMembers)
    }

    /// The name written exactly as `text`, if the list has it.
    #[must_use]
    pub fn parse(text: &str) -> Option<Name> {
        Name::ALL.into_iter().find(|name| name.as_str() == text)
    }

    /// The bounds of a limit; None for a name that is not one.
    fn bounds(self) -> Option<RangeInclusive<u32>> {
        match self {
            Name::Masking(_)
            | Name::ConsentRequired
            | Name::AnalysisSources
            | Name::LiveRetention
            | Name::VoiceMetadata
            | Name::EncryptedVcons
            | Name::UnversionedVcons
            | Name::UnlistedMembers
            | Name::UrlFetch => None,
            Name::SessionIdle => Some(IDLE_SECONDS),
            Name::SessionAbsolute => Some(ABSOLUTE_SECONDS),
        }
    }

    /// The value a stored row's text holds for this name: only text that
    /// [`Value::text`] writes, within the name's bounds.
    #[must_use]
    pub fn read(self, text: &str) -> Option<Value> {
        let value = match self.bounds() {
            None if self.rules() => Value::Rule(Rule::parse(text)?),
            None if self == Name::LiveRetention => Value::Live(LiveRetention::stored(text)?),
            None if self == Name::EncryptedVcons => Value::Encrypted(EncryptedVcons::parse(text)?),
            None if self.admits() => Value::Admit(Admit::parse(text)?),
            None => Value::Flag(text.parse().ok()?),
            Some(bounds) => {
                let seconds = text.parse().ok()?;
                bounds
                    .contains(&seconds)
                    .then_some(Value::Seconds(seconds))?
            }
        };
        (value.text() == text).then_some(value)
    }

    /// The value a change's JSON holds for this name.
    fn taken(self, value: &serde_json::Value) -> Result<Value, SettingError> {
        let Some(bounds) = self.bounds() else {
            if self.rules() {
                return value
                    .as_str()
                    .and_then(Rule::parse)
                    .map(Value::Rule)
                    .ok_or(SettingError::BadValue);
            }
            if self == Name::LiveRetention {
                return value
                    .as_str()
                    .and_then(LiveRetention::written)
                    .map(Value::Live)
                    .ok_or(SettingError::BadValue);
            }
            if self == Name::EncryptedVcons {
                return value
                    .as_str()
                    .and_then(EncryptedVcons::parse)
                    .map(Value::Encrypted)
                    .ok_or(SettingError::BadValue);
            }
            if self.admits() {
                return value
                    .as_str()
                    .and_then(Admit::parse)
                    .map(Value::Admit)
                    .ok_or(SettingError::BadValue);
            }
            return value
                .as_bool()
                .map(Value::Flag)
                .ok_or(SettingError::BadValue);
        };
        let seconds = value.as_u64().ok_or(SettingError::BadValue)?;
        u32::try_from(seconds)
            .ok()
            .filter(|seconds| bounds.contains(seconds))
            .map(Value::Seconds)
            .ok_or(SettingError::OutOfBounds)
    }
}

impl Value {
    /// The value as a stored row keeps it.
    #[must_use]
    pub fn text(self) -> String {
        match self {
            Value::Flag(flag) => flag.to_string(),
            Value::Seconds(seconds) => seconds.to_string(),
            Value::Rule(rule) => rule.as_str().to_owned(),
            Value::Live(live) => live.row(),
            Value::Encrypted(encrypted) => encrypted.as_str().to_owned(),
            Value::Admit(admit) => admit.as_str().to_owned(),
        }
    }

    fn to_json(self) -> serde_json::Value {
        match self {
            Value::Flag(flag) => flag.into(),
            Value::Seconds(seconds) => seconds.into(),
            Value::Rule(rule) => rule.as_str().into(),
            Value::Live(live) => live.shown().into(),
            Value::Encrypted(encrypted) => encrypted.as_str().into(),
            Value::Admit(admit) => admit.as_str().into(),
        }
    }
}

/// The names of a change, comma-separated, in the list's order: what the
/// audit record of the change keeps. It never holds a value.
#[must_use]
pub fn named(changes: &[Change]) -> String {
    let names: Vec<&str> = changes.iter().map(|(name, _)| name.as_str()).collect();
    names.join(",")
}

/// Every setting of one tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// The roles whose masking is off.
    unmasked: Roles,
    idle: u32,
    absolute: u32,
    /// Whether a read of a vCon needs a consent record and a purpose.
    consent_required: bool,
    /// Whether storing a vCon needs each insight to name its source.
    analysis_sources: Rule,
    /// How long a live vCon lives without a renewal.
    live_retention: LiveRetention,
    /// Whether storing a vCon needs each audio recording to name its codec
    /// and sampling rate.
    voice_metadata: Rule,
    /// Whether an encrypted vCon is stored.
    encrypted_vcons: EncryptedVcons,
    /// Whether a vCon with no `vcon` member is stored.
    unversioned_vcons: Admit,
    /// Whether a member no draft defines is taken unlisted.
    unlisted_members: Admit,
    /// Whether storing a vCon fetches and checks the files at its URLs.
    url_fetch: Rule,
}

impl Default for Settings {
    /// What a tenant that set nothing has.
    fn default() -> Settings {
        Settings {
            unmasked: Roles::default(),
            idle: *IDLE_SECONDS.end(),
            absolute: *ABSOLUTE_SECONDS.end(),
            consent_required: false,
            analysis_sources: Rule::Off,
            live_retention: LiveRetention::Off,
            voice_metadata: Rule::Off,
            encrypted_vcons: EncryptedVcons::Auto,
            unversioned_vcons: Admit::Refuse,
            unlisted_members: Admit::Refuse,
            url_fetch: Rule::Off,
        }
    }
}

impl Settings {
    /// The value of one name.
    #[must_use]
    pub fn get(&self, name: Name) -> Value {
        match name {
            Name::Masking(role) => Value::Flag(!self.unmasked.contains(role)),
            Name::SessionIdle => Value::Seconds(self.idle),
            Name::SessionAbsolute => Value::Seconds(self.absolute),
            Name::ConsentRequired => Value::Flag(self.consent_required),
            Name::AnalysisSources => Value::Rule(self.analysis_sources),
            Name::LiveRetention => Value::Live(self.live_retention),
            Name::VoiceMetadata => Value::Rule(self.voice_metadata),
            Name::EncryptedVcons => Value::Encrypted(self.encrypted_vcons),
            Name::UnversionedVcons => Value::Admit(self.unversioned_vcons),
            Name::UnlistedMembers => Value::Admit(self.unlisted_members),
            Name::UrlFetch => Value::Rule(self.url_fetch),
        }
    }

    fn set(&mut self, name: Name, value: Value) {
        match (name, value) {
            (Name::Masking(role), Value::Flag(true)) => {
                self.unmasked = self.unmasked.without(Roles::of(&[role]));
            }
            (Name::Masking(role), Value::Flag(false)) => {
                self.unmasked = self.unmasked.with(Roles::of(&[role]));
            }
            (Name::SessionIdle, Value::Seconds(seconds)) => self.idle = seconds,
            (Name::SessionAbsolute, Value::Seconds(seconds)) => self.absolute = seconds,
            (Name::ConsentRequired, Value::Flag(flag)) => self.consent_required = flag,
            (Name::AnalysisSources, Value::Rule(rule)) => self.analysis_sources = rule,
            (Name::VoiceMetadata, Value::Rule(rule)) => self.voice_metadata = rule,
            (Name::LiveRetention, Value::Live(live)) => self.live_retention = live,
            (Name::EncryptedVcons, Value::Encrypted(encrypted)) => {
                self.encrypted_vcons = encrypted;
            }
            (Name::UnversionedVcons, Value::Admit(admit)) => self.unversioned_vcons = admit,
            (Name::UnlistedMembers, Value::Admit(admit)) => self.unlisted_members = admit,
            (Name::UrlFetch, Value::Rule(rule)) => self.url_fetch = rule,
            // `Name::read` and `Name::taken` give each name its own kind.
            _ => {}
        }
    }

    /// The one rule that spans two names.
    fn whole(self) -> Option<Settings> {
        (self.idle <= self.absolute).then_some(self)
    }

    /// The settings a tenant's stored rows (name, value) make over the
    /// defaults. None for damage: a name outside the list or stored twice,
    /// a value its name does not read, or an idle limit above the absolute
    /// one.
    #[must_use]
    pub fn stored(rows: &[(String, String)]) -> Option<Settings> {
        let mut settings = Settings::default();
        let mut seen = Vec::new();
        for (name, value) in rows {
            let name = Name::parse(name)?;
            if seen.contains(&name) {
                return None;
            }
            seen.push(name);
            settings.set(name, name.read(value)?);
        }
        settings.whole()
    }

    /// These settings after a change: a JSON object of names, each with
    /// its new value or null for its default. Also gives the rows to
    /// write and remove, in the list's order. Nothing of a refused change
    /// is taken.
    ///
    /// # Errors
    ///
    /// A [`SettingError`] for a change that is not an object, names a
    /// setting outside the list, gives a value of the wrong kind or a limit
    /// outside its bounds, or would leave the idle limit above the absolute
    /// one.
    pub fn changed(
        &self,
        change: &serde_json::Value,
    ) -> Result<(Settings, Vec<Change>), SettingError> {
        let change = change.as_object().ok_or(SettingError::BadValue)?;
        if change.keys().any(|name| Name::parse(name).is_none()) {
            return Err(SettingError::UnknownName);
        }
        let mut settings = *self;
        let mut changes = Vec::new();
        for name in Name::ALL {
            let Some(value) = change.get(name.as_str()) else {
                continue;
            };
            let stored = if value.is_null() {
                settings.set(name, Settings::default().get(name));
                None
            } else {
                let value = self.keeping_since(name.taken(value)?);
                settings.set(name, value);
                Some(value)
            };
            changes.push((name, stored));
        }
        let settings = settings.whole().ok_or(SettingError::IdleOverAbsolute)?;
        Ok((settings, changes))
    }

    /// `value`, with the time `live_retention` was set kept when it is
    /// the period these settings already hold: setting the same period
    /// again is no change, and the safety floor does not move.
    fn keeping_since(&self, value: Value) -> Value {
        match (value, self.live_retention) {
            (
                Value::Live(LiveRetention::After {
                    period,
                    since: None,
                }),
                LiveRetention::After {
                    period: held,
                    since: Some(since),
                },
            ) if period == held => Value::Live(LiveRetention::After {
                period,
                since: Some(since),
            }),
            _ => value,
        }
    }

    /// These settings and `changes` (from [`Settings::changed`]) with the
    /// time `live_retention` was set made `now`, nanoseconds since the
    /// epoch, where the change gave a period that is new: what the write
    /// stores. Everything else is as it was.
    #[must_use]
    pub fn stamped(mut self, mut changes: Vec<Change>, now: i64) -> (Settings, Vec<Change>) {
        let stamp = |live: LiveRetention| match live {
            LiveRetention::After {
                period,
                since: None,
            } => LiveRetention::After {
                period,
                since: Some(now),
            },
            other => other,
        };
        self.live_retention = stamp(self.live_retention);
        for (_, value) in &mut changes {
            if let Some(Value::Live(live)) = value {
                *live = stamp(*live);
            }
        }
        (self, changes)
    }

    /// Whether a read of a vCon needs a consent record and a purpose.
    #[must_use]
    pub fn consent_required(&self) -> bool {
        self.consent_required
    }

    /// Whether storing a vCon needs each insight to name its source.
    #[must_use]
    pub fn analysis_sources(&self) -> Rule {
        self.analysis_sources
    }

    /// Whether storing a vCon needs each audio recording to name its codec
    /// and sampling rate.
    #[must_use]
    pub fn voice_metadata(&self) -> Rule {
        self.voice_metadata
    }

    /// Whether storing a vCon fetches and checks the files at its URLs.
    #[must_use]
    pub fn url_fetch(&self) -> Rule {
        self.url_fetch
    }

    /// Whether an encrypted vCon is stored: `Auto` while unset.
    #[must_use]
    pub fn encrypted_vcons(&self) -> EncryptedVcons {
        self.encrypted_vcons
    }

    /// The rules of the vCon's draft these settings relax: none while
    /// `unversioned_vcons` and `unlisted_members` are unset.
    #[must_use]
    pub fn allow(&self) -> vcon::rules::Allow {
        vcon::rules::Allow::default()
            .with_unversioned(self.unversioned_vcons.accepts())
            .with_unlisted_members(self.unlisted_members.accepts())
    }

    /// How long a live vCon lives without a renewal: `Off` while unset.
    #[must_use]
    pub fn live_retention(&self) -> LiveRetention {
        self.live_retention
    }

    /// One object with every name and its value.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        Name::ALL
            .into_iter()
            .map(|name| (name.as_str().to_owned(), self.get(name).to_json()))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::roles::Role;

    fn rows(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    // Success.

    #[test]
    fn the_names_are_a_masking_flag_for_each_tenant_role_and_two_limits() {
        let names: Vec<&str> = Name::ALL.iter().map(|name| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "masking.reader",
                "masking.producer",
                "masking.records",
                "masking.legal",
                "masking.auditor",
                "masking.tenant-admin",
                "session.idle_seconds",
                "session.absolute_seconds",
                "consent_required",
                "analysis_sources",
                "live_retention",
                "voice_metadata",
                "encrypted_vcons",
                "unversioned_vcons",
                "unlisted_members",
                "url_fetch",
            ],
            "the fixed list of names, in the order a reader sees them"
        );
    }

    #[test]
    fn each_name_reads_back_from_its_text() {
        for name in Name::ALL {
            assert_eq!(
                Name::parse(name.as_str()),
                Some(name),
                "{} reads back",
                name.as_str()
            );
        }
    }

    #[test]
    fn unset_settings_mask_every_role_and_keep_the_longest_limits() {
        let unset = Settings::default();
        for role in Role::ALL.into_iter().filter(|role| *role != Role::Operator) {
            assert_eq!(
                unset.get(Name::Masking(role)),
                Value::Flag(true),
                "masking is on for {} while unset",
                role.name()
            );
        }
        assert_eq!(
            unset.get(Name::SessionIdle),
            Value::Seconds(900),
            "15 minutes idle while unset"
        );
        assert_eq!(
            unset.get(Name::SessionAbsolute),
            Value::Seconds(28_800),
            "8 hours at most while unset"
        );
    }

    #[test]
    fn settings_are_shown_as_one_object_with_every_name() {
        assert_eq!(
            Settings::default().to_json(),
            json!({
                "masking.reader": true,
                "masking.producer": true,
                "masking.records": true,
                "masking.legal": true,
                "masking.auditor": true,
                "masking.tenant-admin": true,
                "session.idle_seconds": 900,
                "session.absolute_seconds": 28_800,
                "consent_required": false,
                "analysis_sources": "off",
                "voice_metadata": "off",
                "live_retention": "off",
                "encrypted_vcons": "auto",
                "unversioned_vcons": "refuse",
                "unlisted_members": "refuse",
                "url_fetch": "off",
            }),
            "every name with its value"
        );
    }

    #[test]
    fn a_change_sets_the_names_it_holds_and_leaves_the_others() {
        let body = json!({ "masking.legal": false, "session.idle_seconds": 300 });
        let (now, changes) = Settings::default().changed(&body).expect("a good change");
        assert_eq!(
            now.get(Name::Masking(Role::Legal)),
            Value::Flag(false),
            "set"
        );
        assert_eq!(now.get(Name::SessionIdle), Value::Seconds(300), "set");
        assert_eq!(
            now.get(Name::Masking(Role::Reader)),
            Value::Flag(true),
            "a name the change does not hold stays"
        );
        assert_eq!(
            changes,
            vec![
                (Name::Masking(Role::Legal), Some(Value::Flag(false))),
                (Name::SessionIdle, Some(Value::Seconds(300))),
            ],
            "the rows to write, in the list's order"
        );
    }

    #[test]
    fn consent_is_not_required_while_unset_and_is_a_flag() {
        assert_eq!(
            Settings::default().get(Name::ConsentRequired),
            Value::Flag(false),
            "off while unset"
        );
        let (on, changes) = Settings::default()
            .changed(&json!({ "consent_required": true }))
            .expect("a flag");
        assert_eq!(on.get(Name::ConsentRequired), Value::Flag(true), "on");
        assert_eq!(
            changes,
            vec![(Name::ConsentRequired, Some(Value::Flag(true)))],
            "the row to write"
        );
        let (off, changes) = on
            .changed(&json!({ "consent_required": null }))
            .expect("a null");
        assert_eq!(off, Settings::default(), "the default again");
        assert_eq!(
            changes,
            vec![(Name::ConsentRequired, None)],
            "the row to remove"
        );
        let stored = Settings::stored(&rows(&[("consent_required", "true")])).expect("a row");
        assert_eq!(
            stored.get(Name::ConsentRequired),
            Value::Flag(true),
            "a stored row reads back"
        );
        for bad in [json!("yes"), json!(1), json!(30)] {
            assert_eq!(
                Settings::default()
                    .changed(&json!({ "consent_required": bad }))
                    .err(),
                Some(SettingError::BadValue),
                "{bad} is not a flag"
            );
        }
        assert!(
            Settings::stored(&rows(&[("consent_required", "1")])).is_none(),
            "a row that is not true or false is damage"
        );
    }

    #[test]
    fn analysis_sources_is_off_while_unset_and_takes_off_or_require() {
        assert_eq!(
            Settings::default().analysis_sources(),
            Rule::Off,
            "off while unset"
        );
        let (on, changes) = Settings::default()
            .changed(&json!({ "analysis_sources": "require" }))
            .expect("a good change");
        assert_eq!(on.analysis_sources(), Rule::Require, "set");
        assert_eq!(
            on.to_json()["analysis_sources"],
            json!("require"),
            "shown as written"
        );
        assert_eq!(
            changes,
            vec![(Name::AnalysisSources, Some(Value::Rule(Rule::Require)))],
            "the row to write"
        );
        assert_eq!(
            changes[0].1.map(Value::text).as_deref(),
            Some("require"),
            "stored as text"
        );
        let (off, changes) = on
            .changed(&json!({ "analysis_sources": "off" }))
            .expect("off is a value");
        assert_eq!(off, Settings::default(), "off is the default");
        assert_eq!(
            changes,
            vec![(Name::AnalysisSources, Some(Value::Rule(Rule::Off)))],
            "off is a row, as a masking flag set to its default is"
        );
        let (unset, changes) = on
            .changed(&json!({ "analysis_sources": null }))
            .expect("a null");
        assert_eq!(unset, Settings::default(), "the default again");
        assert_eq!(changes, vec![(Name::AnalysisSources, None)], "the row goes");
    }

    #[test]
    fn analysis_sources_reads_back_from_its_stored_row() {
        let stored = Settings::stored(&rows(&[("analysis_sources", "require")])).expect("a row");
        assert_eq!(stored.analysis_sources(), Rule::Require, "require");
        let stored = Settings::stored(&rows(&[("analysis_sources", "off")])).expect("a row");
        assert_eq!(stored.analysis_sources(), Rule::Off, "off");
        for bad in ["Require", "on", "true", "1", "", "require "] {
            assert!(
                Settings::stored(&rows(&[("analysis_sources", bad)])).is_none(),
                "{bad:?} is damage"
            );
        }
    }

    #[test]
    fn analysis_sources_takes_only_the_two_words() {
        for bad in [
            json!(true),
            json!(1),
            json!("Require"),
            json!("on"),
            json!(["off"]),
        ] {
            assert_eq!(
                Settings::default()
                    .changed(&json!({ "analysis_sources": bad }))
                    .err(),
                Some(SettingError::BadValue),
                "{bad} is not off or require"
            );
        }
        assert_eq!(
            Settings::default()
                .changed(&json!({ "masking.legal": "require" }))
                .err(),
            Some(SettingError::BadValue),
            "a masking name takes no word"
        );
        assert_eq!(
            Settings::default()
                .changed(&json!({ "session.idle_seconds": "off" }))
                .err(),
            Some(SettingError::BadValue),
            "a limit takes no word"
        );
    }

    #[test]
    fn voice_metadata_is_off_while_unset_and_takes_off_or_require() {
        assert_eq!(
            Settings::default().voice_metadata(),
            Rule::Off,
            "off while unset"
        );
        let (on, changes) = Settings::default()
            .changed(&json!({ "voice_metadata": "require" }))
            .expect("a good change");
        assert_eq!(on.voice_metadata(), Rule::Require, "set");
        assert_eq!(
            on.analysis_sources(),
            Rule::Off,
            "the other rule is its own"
        );
        assert_eq!(
            on.to_json()["voice_metadata"],
            json!("require"),
            "shown as written"
        );
        assert_eq!(
            changes,
            vec![(Name::VoiceMetadata, Some(Value::Rule(Rule::Require)))],
            "the row to write"
        );
        assert_eq!(
            changes[0].1.map(Value::text).as_deref(),
            Some("require"),
            "stored as text"
        );
        let (unset, changes) = on
            .changed(&json!({ "voice_metadata": null }))
            .expect("a null");
        assert_eq!(unset, Settings::default(), "the default again");
        assert_eq!(changes, vec![(Name::VoiceMetadata, None)], "the row goes");
    }

    #[test]
    fn voice_metadata_reads_back_from_its_stored_row_and_takes_only_the_two_words() {
        let stored = Settings::stored(&rows(&[("voice_metadata", "require")])).expect("a row");
        assert_eq!(stored.voice_metadata(), Rule::Require, "require");
        assert_eq!(
            stored.analysis_sources(),
            Rule::Off,
            "not the other setting"
        );
        for bad in ["Require", "on", "true", "", "require "] {
            assert!(
                Settings::stored(&rows(&[("voice_metadata", bad)])).is_none(),
                "{bad:?} is damage"
            );
        }
        for bad in [json!(true), json!(1), json!("Require"), json!(["off"])] {
            assert_eq!(
                Settings::default()
                    .changed(&json!({ "voice_metadata": bad }))
                    .err(),
                Some(SettingError::BadValue),
                "{bad} is not off or require"
            );
        }
    }

    #[test]
    fn encrypted_vcons_stores_by_its_value_and_by_the_checks_in_force() {
        for (value, unchecked, stores) in [
            (EncryptedVcons::Auto, false, true),
            (EncryptedVcons::Auto, true, false),
            (EncryptedVcons::Accept, false, true),
            (EncryptedVcons::Accept, true, true),
            (EncryptedVcons::Refuse, false, false),
            (EncryptedVcons::Refuse, true, false),
        ] {
            assert_eq!(
                value.stores(unchecked),
                stores,
                "{value:?}, a check in force that cannot run: {unchecked}"
            );
        }
    }

    #[test]
    fn encrypted_vcons_is_auto_while_unset_and_takes_auto_accept_or_refuse() {
        assert_eq!(
            Settings::default().encrypted_vcons(),
            EncryptedVcons::Auto,
            "auto while unset"
        );
        let (accepting, changes) = Settings::default()
            .changed(&json!({ "encrypted_vcons": "accept" }))
            .expect("a good change");
        assert_eq!(
            accepting.encrypted_vcons(),
            EncryptedVcons::Accept,
            "accept is a value of its own, not the default"
        );
        assert_eq!(
            changes,
            vec![(
                Name::EncryptedVcons,
                Some(Value::Encrypted(EncryptedVcons::Accept))
            )],
            "and a row"
        );
        let (auto, changes) = accepting
            .changed(&json!({ "encrypted_vcons": "auto" }))
            .expect("a good change");
        assert_eq!(auto, Settings::default(), "auto is the default");
        assert_eq!(
            changes,
            vec![(
                Name::EncryptedVcons,
                Some(Value::Encrypted(EncryptedVcons::Auto))
            )],
            "auto is a row, as off is for analysis_sources"
        );
        let (refusing, changes) = Settings::default()
            .changed(&json!({ "encrypted_vcons": "refuse" }))
            .expect("a good change");
        assert_eq!(refusing.encrypted_vcons(), EncryptedVcons::Refuse, "set");
        assert_eq!(
            refusing.voice_metadata(),
            Rule::Off,
            "another setting is its own"
        );
        assert_eq!(
            refusing.to_json()["encrypted_vcons"],
            json!("refuse"),
            "shown as written"
        );
        assert_eq!(
            changes,
            vec![(
                Name::EncryptedVcons,
                Some(Value::Encrypted(EncryptedVcons::Refuse))
            )],
            "the row to write"
        );
        assert_eq!(
            changes[0].1.map(Value::text).as_deref(),
            Some("refuse"),
            "stored as text"
        );
        let (unset, changes) = refusing
            .changed(&json!({ "encrypted_vcons": null }))
            .expect("a null");
        assert_eq!(unset, Settings::default(), "the default again");
        assert_eq!(changes, vec![(Name::EncryptedVcons, None)], "the row goes");
    }

    #[test]
    fn encrypted_vcons_reads_back_from_its_stored_row_and_takes_only_the_two_words() {
        let stored = Settings::stored(&rows(&[("encrypted_vcons", "refuse")])).expect("a row");
        assert_eq!(stored.encrypted_vcons(), EncryptedVcons::Refuse, "refuse");
        let stored = Settings::stored(&rows(&[("encrypted_vcons", "accept")])).expect("a row");
        assert_eq!(stored.encrypted_vcons(), EncryptedVcons::Accept, "accept");
        let stored = Settings::stored(&rows(&[("encrypted_vcons", "auto")])).expect("a row");
        assert_eq!(stored.encrypted_vcons(), EncryptedVcons::Auto, "auto");
        for bad in ["Refuse", "off", "require", "false", "", "refuse "] {
            assert!(
                Settings::stored(&rows(&[("encrypted_vcons", bad)])).is_none(),
                "{bad:?} is damage"
            );
        }
        for bad in [json!(false), json!(0), json!("off"), json!(["refuse"])] {
            assert_eq!(
                Settings::default()
                    .changed(&json!({ "encrypted_vcons": bad }))
                    .err(),
                Some(SettingError::BadValue),
                "{bad} is not auto, accept or refuse"
            );
        }
    }

    #[test]
    fn live_retention_is_off_while_unset_and_takes_off_or_a_period() {
        assert_eq!(
            Settings::default().live_retention(),
            LiveRetention::Off,
            "off while unset"
        );
        let (set, changes) = Settings::default()
            .changed(&json!({ "live_retention": "90d" }))
            .expect("a good change");
        let unstamped = LiveRetention::After {
            period: Retention::Days(90),
            since: None,
        };
        assert_eq!(set.live_retention(), unstamped, "taken, not yet stamped");
        assert_eq!(
            set.to_json()["live_retention"],
            json!("90d"),
            "shown as the period alone"
        );
        assert_eq!(
            changes,
            vec![(Name::LiveRetention, Some(Value::Live(unstamped)))],
            "the row to write"
        );
        let (off, changes) = set
            .changed(&json!({ "live_retention": "off" }))
            .expect("off is a value");
        assert_eq!(off, Settings::default(), "off is the default");
        assert_eq!(
            changes[0].1.map(Value::text).as_deref(),
            Some("off"),
            "stored as text"
        );
        let (unset, changes) = set
            .changed(&json!({ "live_retention": null }))
            .expect("a null");
        assert_eq!(unset, Settings::default(), "the default again");
        assert_eq!(changes, vec![(Name::LiveRetention, None)], "the row goes");
        for period in ["7y", "18m", "1d"] {
            assert!(
                Settings::default()
                    .changed(&json!({ "live_retention": period }))
                    .is_ok(),
                "{period} is a period"
            );
        }
    }

    #[test]
    fn live_retention_refuses_a_zero_period_and_anything_that_is_not_one() {
        for bad in [
            json!("0d"),
            json!("0m"),
            json!("0y"),
            json!("90"),
            json!("90D"),
            json!("-1d"),
            json!("on"),
            json!(""),
            json!(90),
            json!(true),
            json!(["90d"]),
        ] {
            assert_eq!(
                Settings::default()
                    .changed(&json!({ "live_retention": bad }))
                    .err(),
                Some(SettingError::BadValue),
                "{bad} is not off or a period of at least one"
            );
        }
    }

    #[test]
    fn a_stamp_puts_the_time_of_the_write_in_a_new_period_alone() {
        let (set, changes) = Settings::default()
            .changed(&json!({ "live_retention": "90d" }))
            .expect("a good change");
        let (stamped, rows) = set.stamped(changes, 1234);
        let live = LiveRetention::After {
            period: Retention::Days(90),
            since: Some(1234),
        };
        assert_eq!(stamped.live_retention(), live, "stamped");
        assert_eq!(
            rows[0].1.map(Value::text).as_deref(),
            Some("90d@1234"),
            "the row holds the period and when it was set"
        );
        assert_eq!(
            stamped.to_json()["live_retention"],
            json!("90d"),
            "the time is not shown"
        );

        // The same period again is no change: the time stays.
        let (again, changes) = stamped
            .changed(&json!({ "live_retention": "90d" }))
            .expect("the same");
        let (again, _) = again.stamped(changes, 9999);
        assert_eq!(
            again.live_retention(),
            live,
            "the same period keeps its time"
        );

        // Another period is a change: the time is the new write's.
        let (longer, changes) = stamped
            .changed(&json!({ "live_retention": "1y" }))
            .expect("another");
        let (longer, rows) = longer.stamped(changes, 9999);
        assert_eq!(
            longer.live_retention(),
            LiveRetention::After {
                period: Retention::Years(1),
                since: Some(9999)
            },
            "a changed period counts from the change"
        );
        assert_eq!(
            rows[0].1.map(Value::text).as_deref(),
            Some("1y@9999"),
            "stored with it"
        );

        // Off and then on again is a new start.
        let (off, _) = stamped
            .changed(&json!({ "live_retention": "off" }))
            .expect("off");
        let (on, changes) = off
            .changed(&json!({ "live_retention": "90d" }))
            .expect("on");
        assert_eq!(
            on.stamped(changes, 5000).0.live_retention(),
            LiveRetention::After {
                period: Retention::Days(90),
                since: Some(5000)
            },
            "turned on again, it counts from then"
        );

        // A change of another name leaves the time alone.
        let (other, changes) = stamped
            .changed(&json!({ "consent_required": true }))
            .expect("another name");
        assert_eq!(
            other.stamped(changes, 7777).0.live_retention(),
            live,
            "untouched"
        );
    }

    #[test]
    fn live_retention_reads_back_from_its_stored_row_and_damage_is_refused() {
        let stored = Settings::stored(&rows(&[("live_retention", "90d@1234")])).expect("a row");
        assert_eq!(
            stored.live_retention(),
            LiveRetention::After {
                period: Retention::Days(90),
                since: Some(1234)
            },
            "a period and its time"
        );
        let stored = Settings::stored(&rows(&[("live_retention", "off")])).expect("a row");
        assert_eq!(stored.live_retention(), LiveRetention::Off, "off");
        for bad in [
            "90d", "90d@", "@5", "0d@5", "90d@-5", "90d@05", "90d@x", "off@5", "90 d@5", "on", "",
            "90d@5 ",
        ] {
            assert!(
                Settings::stored(&rows(&[("live_retention", bad)])).is_none(),
                "{bad:?} is damage"
            );
        }
    }

    #[test]
    fn a_null_puts_a_name_back_to_its_default() {
        let was = Settings::stored(&rows(&[("session.idle_seconds", "120")])).expect("good rows");
        let (now, changes) = was
            .changed(&json!({ "session.idle_seconds": null }))
            .expect("a good change");
        assert_eq!(now, Settings::default(), "the default again");
        assert_eq!(
            changes,
            vec![(Name::SessionIdle, None)],
            "the row to remove"
        );
    }

    #[test]
    fn stored_rows_read_back_over_the_defaults() {
        let read = Settings::stored(&rows(&[
            ("masking.auditor", "false"),
            ("session.absolute_seconds", "3600"),
            ("session.idle_seconds", "600"),
        ]))
        .expect("good rows");
        assert_eq!(
            read.get(Name::Masking(Role::Auditor)),
            Value::Flag(false),
            "stored"
        );
        assert_eq!(
            read.get(Name::SessionAbsolute),
            Value::Seconds(3600),
            "stored"
        );
        assert_eq!(read.get(Name::SessionIdle), Value::Seconds(600), "stored");
        assert_eq!(
            read.get(Name::Masking(Role::Reader)),
            Value::Flag(true),
            "no row: the default"
        );
    }

    #[test]
    fn a_value_is_written_as_the_text_it_reads_back_from() {
        for (name, value, text) in [
            (Name::Masking(Role::Reader), Value::Flag(false), "false"),
            (Name::Masking(Role::Reader), Value::Flag(true), "true"),
            (Name::SessionIdle, Value::Seconds(60), "60"),
            (Name::SessionAbsolute, Value::Seconds(28_800), "28800"),
        ] {
            assert_eq!(value.text(), text, "{value:?} as text");
            assert_eq!(
                name.read(text),
                Some(value),
                "{text} read as {}",
                name.as_str()
            );
        }
    }

    #[test]
    fn both_limits_take_each_end_of_their_bounds() {
        for (body, name, seconds) in [
            (json!({ "session.idle_seconds": 60 }), Name::SessionIdle, 60),
            (
                json!({ "session.idle_seconds": 900 }),
                Name::SessionIdle,
                900,
            ),
            (
                json!({ "session.absolute_seconds": 900 }),
                Name::SessionAbsolute,
                900,
            ),
            (
                json!({ "session.absolute_seconds": 28_800 }),
                Name::SessionAbsolute,
                28_800,
            ),
        ] {
            let (now, _) = Settings::default()
                .changed(&body)
                .unwrap_or_else(|error| panic!("{body} is within the bounds: {error:?}"));
            assert_eq!(now.get(name), Value::Seconds(seconds), "{body}");
        }
    }

    #[test]
    fn a_change_that_states_the_value_a_name_has_still_writes_its_row() {
        let (now, changes) = Settings::default()
            .changed(&json!({ "masking.reader": true }))
            .expect("a good change");
        assert_eq!(now, Settings::default(), "nothing differs");
        assert_eq!(
            changes,
            vec![(Name::Masking(Role::Reader), Some(Value::Flag(true)))],
            "the name is set, not unset: its row is written"
        );
    }

    #[test]
    fn both_limits_may_change_together_to_a_pair_neither_could_reach_alone() {
        let was = Settings::stored(&rows(&[
            ("session.absolute_seconds", "300"),
            ("session.idle_seconds", "120"),
        ]))
        .expect("good rows");
        let body = json!({ "session.idle_seconds": 600, "session.absolute_seconds": 1200 });
        let (now, _) = was.changed(&body).expect("the pair is good");
        assert_eq!(now.get(Name::SessionIdle), Value::Seconds(600), "idle");
        assert_eq!(
            now.get(Name::SessionAbsolute),
            Value::Seconds(1200),
            "absolute"
        );
    }

    #[test]
    fn the_idle_limit_may_equal_the_absolute_one() {
        let body = json!({ "session.idle_seconds": 600, "session.absolute_seconds": 600 });
        let (now, _) = Settings::default().changed(&body).expect("equal is good");
        assert_eq!(now.get(Name::SessionIdle), Value::Seconds(600), "idle");
    }

    // Failure.

    #[test]
    fn a_name_outside_the_list_is_refused() {
        for name in [
            "masking",
            "masking.operator",
            "masking.nobody",
            "session.idle",
            "bulk_export",
            "",
        ] {
            assert_eq!(
                Settings::default().changed(&json!({ name: true })),
                Err(SettingError::UnknownName),
                "{name:?} is not a setting"
            );
        }
    }

    #[test]
    fn a_masking_flag_takes_only_true_or_false() {
        for value in [json!("off"), json!(0), json!(1), json!([]), json!({})] {
            assert_eq!(
                Settings::default().changed(&json!({ "masking.reader": value })),
                Err(SettingError::BadValue),
                "{value} is not a flag"
            );
        }
    }

    #[test]
    fn a_limit_takes_only_a_whole_number() {
        for value in [
            json!("300"),
            json!(300.5),
            json!(-300),
            json!(true),
            json!([300]),
        ] {
            assert_eq!(
                Settings::default().changed(&json!({ "session.idle_seconds": value })),
                Err(SettingError::BadValue),
                "{value} is not a whole number of seconds"
            );
        }
    }

    #[test]
    fn an_idle_limit_outside_its_bounds_is_refused() {
        for seconds in [0, 59, 901, 28_800] {
            assert_eq!(
                Settings::default().changed(&json!({ "session.idle_seconds": seconds })),
                Err(SettingError::OutOfBounds),
                "{seconds} s idle"
            );
        }
    }

    #[test]
    fn an_absolute_limit_outside_its_bounds_is_refused() {
        for seconds in [0, 299, 28_801, 86_400] {
            assert_eq!(
                Settings::default().changed(&json!({ "session.absolute_seconds": seconds })),
                Err(SettingError::OutOfBounds),
                "{seconds} s at most"
            );
        }
    }

    #[test]
    fn an_idle_limit_above_the_absolute_one_is_refused() {
        let body = json!({ "session.idle_seconds": 900, "session.absolute_seconds": 600 });
        assert_eq!(
            Settings::default().changed(&body),
            Err(SettingError::IdleOverAbsolute),
            "both in one change"
        );
        let was = Settings::stored(&rows(&[("session.absolute_seconds", "300")]));
        assert_eq!(was, None, "stored rows hold the rule too: idle is 900");
        let was = Settings::stored(&rows(&[
            ("session.absolute_seconds", "300"),
            ("session.idle_seconds", "120"),
        ]))
        .expect("good rows");
        assert_eq!(
            was.changed(&json!({ "session.idle_seconds": 301 })),
            Err(SettingError::IdleOverAbsolute),
            "against the absolute limit already set"
        );
    }

    #[test]
    fn a_change_that_is_not_an_object_is_refused() {
        for body in [json!([]), json!("masking.reader"), json!(null), json!(7)] {
            assert_eq!(
                Settings::default().changed(&body),
                Err(SettingError::BadValue),
                "{body} is not an object of names"
            );
        }
    }

    #[test]
    fn one_bad_name_refuses_the_whole_change() {
        let body = json!({ "masking.reader": false, "masking.nobody": false });
        assert_eq!(
            Settings::default().changed(&body),
            Err(SettingError::UnknownName),
            "nothing of the change is taken"
        );
    }

    #[test]
    fn a_stored_row_with_an_unknown_name_is_damage() {
        assert_eq!(
            Settings::stored(&rows(&[("masking.operator", "true")])),
            None,
            "not a default"
        );
    }

    #[test]
    fn a_stored_value_that_does_not_read_back_is_damage() {
        for (name, value) in [
            ("masking.reader", "on"),
            ("masking.reader", "TRUE"),
            ("masking.reader", ""),
            ("session.idle_seconds", "0300"),
            ("session.idle_seconds", "+300"),
            ("session.idle_seconds", "300 "),
            ("session.idle_seconds", "59"),
            ("session.absolute_seconds", "28801"),
            ("session.absolute_seconds", "4294967296"),
        ] {
            assert_eq!(
                Settings::stored(&rows(&[(name, value)])),
                None,
                "{name} = {value:?}"
            );
        }
    }

    #[test]
    fn a_name_stored_twice_is_damage() {
        assert_eq!(
            Settings::stored(&rows(&[
                ("masking.reader", "false"),
                ("masking.reader", "true"),
            ])),
            None,
            "one row for a name"
        );
    }

    #[test]
    fn a_name_in_other_letters_is_not_the_name() {
        for name in [
            "Masking.reader",
            "masking.Reader",
            " masking.reader",
            "masking.reader ",
            "masking.tenant_admin",
            "session.idle_seconds\n",
        ] {
            assert_eq!(Name::parse(name), None, "{name:?}");
        }
    }

    // Edge.

    #[test]
    fn an_empty_change_changes_nothing() {
        let (now, changes) = Settings::default()
            .changed(&json!({}))
            .expect("an empty object is a change of nothing");
        assert_eq!(now, Settings::default(), "as it was");
        assert!(changes.is_empty(), "no row to write: {changes:?}");
    }

    #[test]
    fn no_rows_are_the_defaults() {
        assert_eq!(
            Settings::stored(&[]),
            Some(Settings::default()),
            "a tenant that set nothing"
        );
    }

    #[test]
    fn a_null_for_a_name_never_set_removes_nothing_and_is_not_an_error() {
        let (now, changes) = Settings::default()
            .changed(&json!({ "masking.legal": null }))
            .expect("a good change");
        assert_eq!(now, Settings::default(), "as it was");
        assert_eq!(
            changes,
            vec![(Name::Masking(Role::Legal), None)],
            "the removal is still asked of the table"
        );
    }

    #[test]
    fn putting_the_absolute_limit_back_under_a_shorter_idle_limit_is_good() {
        let was = Settings::stored(&rows(&[
            ("session.absolute_seconds", "300"),
            ("session.idle_seconds", "120"),
        ]))
        .expect("good rows");
        let (now, _) = was
            .changed(&json!({ "session.absolute_seconds": null }))
            .expect("8 hours is above 120 s");
        assert_eq!(
            now.get(Name::SessionAbsolute),
            Value::Seconds(28_800),
            "the default"
        );
        assert_eq!(now.get(Name::SessionIdle), Value::Seconds(120), "kept");
    }

    #[test]
    fn putting_the_idle_limit_back_above_a_shorter_absolute_limit_is_refused() {
        let was = Settings::stored(&rows(&[
            ("session.absolute_seconds", "300"),
            ("session.idle_seconds", "120"),
        ]))
        .expect("good rows");
        assert_eq!(
            was.changed(&json!({ "session.idle_seconds": null })),
            Err(SettingError::IdleOverAbsolute),
            "the default idle limit, 900 s, is above 300 s"
        );
    }

    #[test]
    fn the_changes_come_in_the_lists_order_whatever_the_bodys_order() {
        let body = json!({
            "session.absolute_seconds": 3600,
            "masking.tenant-admin": false,
            "masking.reader": false,
        });
        let (_, changes) = Settings::default().changed(&body).expect("a good change");
        let names: Vec<&str> = changes.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "masking.reader",
                "masking.tenant-admin",
                "session.absolute_seconds"
            ],
            "one order for the rows and the audit target"
        );
    }

    #[test]
    fn a_whole_number_written_with_a_fraction_of_zero_is_not_taken() {
        assert_eq!(
            Settings::default().changed(&json!({ "session.idle_seconds": 300.0 })),
            Err(SettingError::BadValue),
            "300.0 is a float in JSON"
        );
    }

    #[test]
    fn a_number_past_32_bits_is_out_of_bounds_not_a_crash() {
        assert_eq!(
            Settings::default().changed(&json!({ "session.absolute_seconds": 4_294_967_296_u64 })),
            Err(SettingError::OutOfBounds),
            "a whole number, too large"
        );
    }

    #[test]
    fn the_bounds_are_the_ones_the_pages_state() {
        assert_eq!(IDLE_SECONDS, 60..=900, "one minute to 15 minutes");
        assert_eq!(ABSOLUTE_SECONDS, 300..=28_800, "5 minutes to 8 hours");
    }

    #[test]
    fn each_error_names_itself_for_a_problem_detail() {
        assert_eq!(
            SettingError::UnknownName.to_string(),
            "a name is not a setting",
            "unknown name"
        );
        assert_eq!(
            SettingError::BadValue.to_string(),
            "a value is not of its setting's kind",
            "bad value"
        );
        assert_eq!(
            SettingError::OutOfBounds.to_string(),
            "a limit is outside its bounds",
            "out of bounds"
        );
        assert_eq!(
            SettingError::IdleOverAbsolute.to_string(),
            "the idle limit is above the absolute limit",
            "idle over absolute"
        );
    }

    #[test]
    fn the_names_written_together_are_the_audit_target() {
        let body = json!({ "masking.reader": false, "session.idle_seconds": null });
        let (_, changes) = Settings::default()
            .changed(&json!({ "masking.reader": false }))
            .expect("a good change");
        assert_eq!(named(&changes), "masking.reader", "one name");
        let was = Settings::default();
        let (_, changes) = was.changed(&body).expect("a good change");
        assert_eq!(
            named(&changes),
            "masking.reader,session.idle_seconds",
            "names only, never a value"
        );
        assert_eq!(named(&[]), "", "no name");
    }
}
