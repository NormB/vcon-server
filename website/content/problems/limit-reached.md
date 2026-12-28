+++
title = "limit-reached"
template = "problem.html"
[extra]
status = 503
problem_title = "The tenant key must be rotated"
areas = ["store", "server"]
no_example = "This page shows no answer. It would need more than four thousand million stored vCons."
+++

## What happened {#when}

Each [tenant](@/docs/glossary.md#tenant) has a key with which the server protects the key of every stored [vCon](@/docs/glossary.md#vcon). One
such key may be used 4,294,967,296 times (2<sup>32</sup>), and then it is no longer safe
to use. This one has reached that number, so the server stores nothing more for this
tenant. Everything that is stored can be read.

The server has warned about it since the half: in its log, in `vcon-server check` and in
the metric `vcon_keys_past_wrap_warning`.

## What to do {#what-to-do}

This is for the operator of the server. To rotate a key means to make a new one and to
protect everything again with it. The vCons themselves are not written again.

1. See how often the key was used. This needs a key with the [scope](@/docs/glossary.md#scope) `metrics`:

   ```sh
   METRICS=$(sudo -u vcon vcon-server key create --operator --scope metrics --label count-uses --config $CONFIG | jq -r .token)
   curl -sS "$URL/metrics" -H "Authorization: Bearer $METRICS" | grep '^vcon_tenant_key_wraps'
   ```

   ```text
   vcon_tenant_key_wraps{tenant="<tenant id>"} <number>
   ```

2. Make a [backup](@/docs/backup-and-restore.md).

3. Stop the server, rotate the key and start the server again:

   ```sh
   sudo systemctl stop vcon-server
   sudo -u vcon vcon-server rekey tenant "$TENANT" --config $CONFIG
   sudo systemctl start vcon-server
   ```

## How to see that it is repaired

The number begins again near 0:

```sh
curl -sS --retry 10 --retry-delay 1 --retry-connrefused "$URL/metrics" -H "Authorization: Bearer $METRICS" 2>/dev/null | grep '^vcon_tenant_key_wraps'
```

```text
vcon_tenant_key_wraps{tenant="<tenant id>"} <number>
```

## Can I send the request again?

Yes, and you must, after the rotation: what was refused is not kept anywhere.

## Related

- [Rotate keys](@/docs/rotate-keys.md#rotate-the-tenant-key-and-the-master-key)
- [`master-key-limit`](@/problems/master-key-limit.md): the same for the key of the
  whole server.
