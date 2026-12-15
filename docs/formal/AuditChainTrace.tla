\* SPDX-License-Identifier: MIT OR Apache-2.0
\* SPDX-FileCopyrightText: The vcon-server contributors
--------------------------- MODULE AuditChainTrace ---------------------------
(***************************************************************************)
(* Trace check: TLC searches for a behaviour of AuditChain whose           *)
(* observable steps are, in order, the events a test recorded. TraceData   *)
(* (written by check.py from a traces/*.jsonl file) defines Trace. Steps   *)
(* that change nothing a test sees (the tick's labels, the start's checks  *)
(* while it has not finished, a restart) may fall between two events.      *)
(* A trace is a behaviour of the spec exactly when TLC reports             *)
(* TraceNotDone violated: the search reached the trace's end.              *)
(***************************************************************************)
EXTENDS AuditChain, TraceData

VARIABLE i

\* The model's ticks go through the tenants in the order the code's do.
ASSUME TOrder = TraceOrder

TraceVars == <<vars, i>>

Match(e) ==
    CASE e.e = "append" ->
            /\ Len(cat'[e.t].log) = Len(cat[e.t].log) + 1
            /\ UNCHANGED srv
      [] e.e = "admin" ->
            /\ srv'.admin = srv.admin + 1
            /\ UNCHANGED cat
      [] e.e = "cp" ->
            Len(cat'[e.t].cps) = Len(cat[e.t].cps) + 1
      [] e.e = "admin_cp" ->
            srv'.adminCp > srv.adminCp
      [] e.e = "server_cp" ->
            /\ Len(srv'.scps) = Len(srv.scps) + 1
            /\ SNewest(srv').n = e.n
      [] e.e = "anchor" ->
            /\ Len(afile') = Len(afile) + 1
            /\ afile'[Len(afile')].kind = "ok"
      [] e.e = "stop" ->
            /\ up /\ ~up'
            /\ crashes' = crashes + 1
      [] e.e = "restore_tenant" ->
            /\ restores' = restores + 1
            /\ cat'[e.t] # cat[e.t]
            /\ Len(cat'[e.t].log) = e.log
            /\ Len(cat'[e.t].cps) = e.cps
      [] e.e = "restore_server" ->
            /\ restores' = restores + 1
            /\ srv' # srv
            /\ Len(srv'.scps) = e.scps
      [] e.e = "start" ->
            /\ ~serving /\ serving'
            /\ refused' = e.refused
            /\ unchecked' = e.unchecked
      [] e.e = "start_refused" ->
            /\ up /\ ~up'
            /\ crashes' = crashes
            /\ check'.result = e.result

\* A step no test observes.
Silent ==
    /\ UNCHANGED <<cat, srv, afile, tail, serving, restores, crashes>>
    /\ up' = up \/ (~up /\ up')

TraceInit == Init /\ i = 1

TraceNext ==
    \/ /\ i <= Len(Trace)
       /\ FullNext
       /\ Match(Trace[i])
       /\ i' = i + 1
    \/ /\ FullNext
       /\ Silent
       /\ i' = i

TraceSpec == TraceInit /\ [][TraceNext]_TraceVars

TraceNotDone == i <= Len(Trace)
=============================================================================
