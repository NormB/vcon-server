+++
title = "method-not-allowed"
template = "problem.html"
[extra]
status = 405
problem_title = "The route does not take the method"
areas = ["access"]
+++

## What happened {#when}

The address exists, and does not take this method, such as `GET`, `POST`, `PUT` or
`DELETE`. No key was looked at, and nothing was changed.

```sh
curl -sS -X DELETE "$URL/key" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 405,
  "title": "The route does not take the method",
  "type": "https://vcon-server.com/problems/method-not-allowed"
}
```

## What to do {#what-to-do}

The answer has a header `Allow` with the methods that the address takes:

```sh
curl -sS -o /dev/null -D - -X DELETE "$URL/key" -H "Authorization: Bearer $KEY" | grep -i '^allow'
```

```text
allow: GET,HEAD
```

Use one of them. Two usual causes:

- `curl` sends `POST` as soon as there is a `-d`. For another method add
  `-X PUT`, for example.
- A redirect in front of the server turned a `POST` into a `GET`. Send to the final
  address.

## Can I send the request again?

Yes, with a method that the address takes.

## Related

- [HTTP API](@/docs/http-api.md): each address with its methods.
- [`no-route`](@/problems/no-route.md)
