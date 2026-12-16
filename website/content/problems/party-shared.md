+++
title = "party-shared"
template = "problem.html"
[extra]
status = 409
problem_title = "A part the erasure would touch is shared with another party"
+++

## When

`POST /vcons/{uuid}/erase-party` would erase a dialog, analysis or attachment that names another party too, such as a recording of both sides of a call, or in a vCon of 0.5.0 a session of two parties. The server cannot separate one party's voice or words from the other's. The problem's `shared` member lists the indices of those parts under `dialog`, `sessions`, `events`, `analysis` and `attachments`.

## What to do

Send the request again with `"shared": "erase"` if the other party's content in those parts may be erased too, or leave the vCon as it is. Nothing was changed.
