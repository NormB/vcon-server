// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `POST /legal/person-find`: in which vCons a person is, for a person who
//! asks for access or erasure. person.rs holds the rule for what is asked
//! and what matches, store/person.rs the walk. It needs the `legal` scope
//! and asks for no consent: who withdrew it has the same right. What was
//! asked comes into no log and no answer.

use std::sync::Arc;
use std::time::Instant;

use axum::body::Body;
use axum::extract::State;
use axum::http::header::CONTENT_LENGTH;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::Value;

use super::search_route::is_json;
use super::{App, Problem, admit_with_body, blocking, json_answer, refusal};
use crate::access::Scope;
use crate::audit::Action;
use crate::person::{BODY_LIMIT, Person};
use crate::query::BadQuery;
use crate::store::{Bounds, Caller, Place};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    person: Value,
    /// `next` of the call before.
    after: Option<String>,
}

/// The person, and the place to go on from with the mark of whose run it is.
type Read = (Person, Option<(Place, String)>);

fn read(body: &[u8]) -> Result<Read, BadQuery> {
    let asked: Asked = serde_json::from_slice(body).map_err(|_| BadQuery)?;
    let after = asked
        .after
        .map(|text| {
            let (place, mark) = text.split_once('.').ok_or(BadQuery)?;
            Ok((Place::parse(place).ok_or(BadQuery)?, mark.to_owned()))
        })
        .transpose()?;
    Ok((Person::from_json(&asked.person)?, after))
}

/// One call looks at the next versions kept and says where to go on.
pub(super) async fn find(State(app): State<Arc<App>>, headers: HeaderMap, body: Body) -> Response {
    let action = Action::PersonFind;
    // A longer one is not read at all, and refused as what it is.
    let long = headers
        .get(CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok()?.parse::<usize>().ok())
        .is_some_and(|length| length > BODY_LIMIT);
    let body = if long {
        Body::empty()
    } else {
        Body::new(http_body_util::Limited::new(body, BODY_LIMIT))
    };
    let (admitted, body) = match admit_with_body(&app, &headers, body, Scope::Legal, action).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    let (key, tenant) = (admitted.caller.key, admitted.tenant);
    let asked = if is_json(&headers) {
        read(&body).map_err(|_| Problem::BadQuery)
    } else {
        Err(Problem::UnsupportedMediaType)
    };
    let asked = asked.and_then(|(person, after)| {
        let mark = admitted
            .store
            .person_mark(&person)
            .map_err(Problem::Store)?;
        let after = match after {
            Some((_, of)) if of != mark => return Err(Problem::BadQuery),
            after => after.map(|(place, _)| place),
        };
        Ok((person, after, mark))
    });
    let asked = asked.and_then(|asked| {
        let turn = app.persons.take(key, tenant, Instant::now());
        turn.map(|turn| (asked, turn)).ok_or(Problem::SearchBusy)
    });
    let ((person, after, mark), mut turn) = match asked {
        Ok(asked) => asked,
        Err(problem) => {
            let entry = refusal(key, action, problem);
            return app
                .refuse(Some(tenant), entry, problem)
                .await
                .into_response();
        }
    };
    let bounds = Bounds::new(app.limits.inflated);
    let store = admitted.store.clone();
    // The Store records its own outcomes. The turn is held until it ends,
    // and then for the next call, also when this one failed.
    let walked = blocking(move || {
        let walked = store.person_find(&Caller { key }, &person, after, &bounds);
        if walked.as_ref().map_or(true, |walked| walked.next.is_some()) {
            turn.goes_on();
        }
        drop(turn);
        walked
    })
    .await;
    match walked {
        Ok(walked) => json_answer(StatusCode::OK, &walked.to_json(&mark)),
        Err(error) => Problem::Store(error).into_response(),
    }
}
