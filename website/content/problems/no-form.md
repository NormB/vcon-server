+++
title = "no-form"
template = "problem.html"
[extra]
status = 422
problem_title = "The body is in no vCon form"
+++

## When

The object is neither signed (`payload` and `signatures`), encrypted (`ciphertext` and `recipients`) nor unsigned (any of `parties`, `dialog`, `analysis`, `attachments`, `sessions`, `events`). A `uuid` alone marks no form: an unsigned vCon with nothing in it yet has `"parties": []`.

## What to do

Send a vCon.
