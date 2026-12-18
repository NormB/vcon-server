+++
title = "bad-setting"
template = "problem.html"
[extra]
status = 422
problem_title = "A setting's name or value is not one a tenant may set"
+++

## When

`PUT /tenant/settings` was sent a body that is not a JSON object of
setting names, or that holds:

- a name outside the list of settings;
- a value of the wrong kind: a masking setting and `consent_required` take
  `true` or `false`, a session limit takes a whole number of seconds,
  `analysis_sources`, `voice_metadata` and `url_fetch` take `off` or
  `require`, `unversioned_vcons` and `unlisted_members` take `refuse` or
  `accept`, `encrypted_vcons` takes `auto`, `accept` or `refuse`, and
  `live_retention` takes `off` or a period of
  one or more years, months or days, such as `7y`, `18m` or `90d`;
- a session limit outside its bounds: `session.idle_seconds` is 60 to 900,
  and `session.absolute_seconds` is 300 to 28800;
- limits that would leave `session.idle_seconds` above
  `session.absolute_seconds`, counting the values already set.

Nothing of a refused change is stored.

## What to do

Read the names and their values with `GET /tenant/settings`, and send only
those names. To put a name back to its default, send `null` as its value.
See [administer a tenant with a key](@/docs/tenant-administration.md).
