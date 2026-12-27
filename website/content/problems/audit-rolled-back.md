+++
title = "audit-rolled-back"
template = "problem.html"
[extra]
status = 503
problem_title = "The tenant's audit log is behind the server checkpoint"
+++

## When

At its start the server found the tenant's audit log behind, or different from, what the newest server checkpoint holds of it: the tenant's catalog was put back from an older copy. The server refuses every request to that tenant except `GET /health` until a start finds its log whole. Every other tenant is served.

## What to do

Tell the operator. `vcon-server check` names the tenant and how its log stands. The operator puts back the newest copy of the tenant's catalog, then starts the server again. Until then `rekey tenant` is refused for this tenant too (since 0.7.4).

Since 0.7.4 the server removes no object of a tenant it refuses, so the vCons that the newest catalog names are still there. Before 0.7.4 the start removed the objects that the older catalog did not name. Restore those from a backup, or from the bucket's own copies.
