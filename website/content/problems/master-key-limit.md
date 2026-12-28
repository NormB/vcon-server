+++
title = "master-key-limit"
template = "problem.html"
[extra]
status = 503
problem_title = "The master key must be rotated"
areas = ["admin", "server"]
no_example = "This page shows no answer. It would need more than four thousand million tenants or key rotations."
+++

## What happened {#when}

The [master key](@/docs/glossary.md#master-key) is a file with which the server protects the keys of all [tenants](@/docs/glossary.md#tenant). It may
be used 4,294,967,296 times (2<sup>32</sup>), and then it is no longer safe to use. This
one has reached that number, so no tenant can be made and no tenant key can be rotated.
Storing and reading go on.

## What to do {#what-to-do}

This is for the operator of the server.

1. See how often the key was used. This needs a key with the [scope](@/docs/glossary.md#scope) `metrics`:

   ```sh
   METRICS=$(sudo -u vcon vcon-server key create --operator --scope metrics --label count-uses --config $CONFIG | jq -r .token)
   curl -sS "$URL/metrics" -H "Authorization: Bearer $METRICS" | grep '^vcon_master_key_wraps'
   ```

   ```text
   vcon_master_key_wraps <number>
   ```

2. Follow [rotate the tenant key and the master key](@/docs/rotate-keys.md#rotate-the-tenant-key-and-the-master-key).
   It has every command: a backup first, then the server stopped, a new key file,
   `vcon-server rekey master`, the new file in the configuration, a check and the start.
   Keep the old key file until that page says that you may destroy it: older backups can
   be opened only with it.

## How to see that it is repaired

`vcon_master_key_wraps` is a small number again, about the number of your tenants.

## Can I send the request again?

Yes, after the rotation. No tenant was made before that.

## Related

- [`limit-reached`](@/problems/limit-reached.md): the same for the key of one tenant.
- [Key rotation](@/docs/operations.md#key-rotation)
