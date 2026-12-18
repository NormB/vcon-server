+++
title = "search-busy"
template = "problem.html"
[extra]
status = 503
problem_title = "Too many searches are running"
+++

## When

A search (`POST /vcons/search` or the MCP tool `vcon_search`) came while another search of the same tenant was running, or while `search.concurrent` searches were running on the server (2 unless configured, or the host's number of cores if that is fewer). A tenant runs one search at a time. The search did not run, and the refusal is counted in the tenant's audit log, one record a minute.

## What to do

Search again when the running search has answered. A search runs for at most `search.max_seconds` seconds (5 unless configured).
