+++
title = "party-not-found"
template = "problem.html"
[extra]
status = 404
problem_title = "The vCon's current version has no party at this index"
+++

## When

`POST /vcons/{uuid}/erase-party` names a `party` index that is not in the `parties` array of the vCon's current version, or the version has no `parties` array.

## What to do

Read the vCon, find the party's index in `parties`, and send that index. The index is a position: a replace that reorders the array changes which party an index names, so send the `ETag` you read with it in `If-Match`.
