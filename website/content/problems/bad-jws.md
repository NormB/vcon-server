+++
title = "bad-jws"
template = "problem.html"
[extra]
status = 422
problem_title = "A signature lacks a member or has a malformed one"
+++

## When

In a signed vCon, `signatures` is not an array of one Signature Object or more, or has more than 16 of them (since 0.7.3; since 0.7.4 `detail` says how many there are and how many are taken), or one of them:

- has no `header` object or no `signature`;
- has a `signature` that is not base64url without padding, or is empty under an algorithm other than `none`;
- has a `protected` that is neither empty nor base64url of a JSON object;
- has an `alg` that is not a string, or is empty;
- signs a vCon that says `"vcon": "0.4.0"` and has no `protected` member, which section 5.2.1 of draft-ietf-vcon-vcon-core-04 asks for;
- signs a vCon that says `"vcon": "0.5.0"` and has a `protected` member for an empty protected header, which section 6.2.1 of draft-ietf-vcon-vcon-core-05 forbids.

A vCon that does not say its version is refused only when its signatures break a rule of each version. Every signed layer of a vCon that was signed again is checked.

## What to do

Send a JWS in general JSON serialization whose Signature Objects each have `header`, `protected` and `signature`, with at least one parameter, `alg`, in the protected header. Both versions of the draft take that.
