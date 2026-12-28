+++
title = "bad-csrf"
template = "problem.html"
[extra]
status = 403
problem_title = "The session's CSRF token is missing or wrong"
areas = ["access"]
no_example = "This page has no example. The answer needs a user who has signed in, and this release has no way to sign in yet."
+++

## What happened {#when}

A web page sent a request in the session of a signed-in user, and the second
proof was missing or wrong. Beside the cookie, which the browser sends by itself,
the page has to send a token that only a page of this server can know. Without
that rule, a page of somebody else could act for the user. CSRF is the name of
that attack: cross-site request forgery.

You meet this only if you write a web page for the server. A script uses a key and
never needs the token.

## What to do {#what-to-do}

1. Ask `GET /session`. The member `csrf_token` of the answer is the token.
2. Send it in the header `X-CSRF-Token` with every other request of the session.
3. If the session gets a new id, for example after a second sign-in step, its
   token is new too. Ask again.

## Can I send the request again?

Yes, with the right token. Nothing was changed, and the session goes on. Each
refusal is counted in the audit log.

## Related

- [Sessions](@/docs/session-origin.md)
- [`bad-origin`](@/problems/bad-origin.md)
