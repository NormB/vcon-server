+++
title = "encrypted-refused"
template = "problem.html"
[extra]
status = 422
problem_title = "The tenant does not store encrypted vCons"
areas = ["signed"]
needs = "a tenant that asks for the source of each analysis, <code>analysis_sources = require</code>"
before = '''
settings '{"analysis_sources": "require"}'
'''
after = '''
settings '{"analysis_sources": null, "encrypted_vcons": null}'
'''
+++

## What happened {#when}

The server cannot look into an [encrypted vCon](@/docs/glossary.md#encrypted-vcon). The [tenant](@/docs/glossary.md#tenant) asks for a check that needs the
content, so the server refused the vCon rather than store it unchecked. Or the tenant takes no
encrypted vCons at all. Nothing was stored.

```sh
cat > encrypted.vcon <<'EOF'
{
  "unprotected": {"uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c5a", "enc": "A256CBC-HS512"},
  "recipients": [{"header": {"alg": "RSA-OAEP"}, "encrypted_key": "a2V5"}],
  "iv": "bm9uY2U", "ciphertext": "Y29udGVudA", "tag": "dGFn"
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @encrypted.vcon | jq .
```

```text
{
  "detail": "The server cannot read an encrypted vCon, so analysis_sources cannot be checked on it. To store it unchecked, set the tenant's setting encrypted_vcons to accept.",
  "status": 422,
  "title": "The tenant does not store encrypted vCons",
  "type": "https://vcon-server.com/problems/encrypted-refused",
  "unchecked": [
    "analysis_sources"
  ]
}
```

`unchecked` lists the checks that cannot be made. If it is empty, the tenant takes no encrypted
vCons, or the server cannot read the settings of the tenant.

## What to do {#what-to-do}

Choose one:

- **Send the vCon signed or plain.** The server encrypts what it stores in any case, with a key
  of its own for each vCon.
- **Store it unchecked.** The administrator of the tenant decides this, with a key that has the
  [scope](@/docs/glossary.md#scope) `tenant_admin`. The server then writes into its log that it stored a vCon that it could
  not check:

  ```sh
  curl -sS -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
    -d '{"encrypted_vcons": "accept"}' | jq -r .encrypted_vcons
  ```

  ```text
  accept
  ```

- **Give the server the key of the tenant,** so that it can open the vCon for the check. This is
  for the operator: see
  [encrypted vCons that a tenant's key opens](@/docs/configuration.md#encrypted-vcons-a-tenant-s-key-opens).

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @encrypted.vcon
```

```text
201
```

## Can I send the request again?

Yes, after one of these.

## Related

- [Encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons)
- [`undecryptable`](@/problems/undecryptable.md): the server has the key, and it does not fit.
