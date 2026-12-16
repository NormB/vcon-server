\* SPDX-License-Identifier: MIT OR Apache-2.0
\* SPDX-FileCopyrightText: The vcon-server contributors
----------------------------- MODULE AuditChain -----------------------------
(***************************************************************************)
(* The audit chain's checkpoint, anchor and restore protocol, as branch    *)
(* feat/audit-chain's commit "3a" has it. README.md beside this            *)
(* file traces every action and property to the code.                      *)
(*                                                                         *)
(* Durable state: each tenant catalog (its log and its checkpoints),       *)
(* server.sqlite (the admin log and the server checkpoints) and the anchor *)
(* file. Volatile state: the start's refused set and the tick's locals.    *)
(* A record, a checkpoint and a server checkpoint each get an id of its    *)
(* own: an id stands for a hash, so two checkpoints made at different      *)
(* times never compare equal.                                              *)
(*                                                                         *)
(* The Fix* constants switch on the fixes README.md names: all TRUE is   *)
(* the code as written (feat/audit-chain's F6), all FALSE is 3a.           *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets, TLC

CONSTANTS
    Tenants,        \* the tenant ids
    AnchorOn,       \* [audit.anchor] file is set
    MaxAppends,     \* tenant records appended, all tenants, in one behaviour
    MaxAdmin,       \* admin log records appended
    MaxCrashes,     \* stops of the process: a kill, a power cut, a stop
    MaxRestores,    \* restores of a tenant catalog or of server.sqlite
    MaxFaults,      \* faults of the kinds in Faults, all kinds together
    Faults,         \* a subset of {"torn", "lost", "cpFail", "srvFail", "unreadable"}
    FixTornTail,    \* an anchor append first cuts a torn last line away
    FixUnreadable,  \* a tenant the start could not read is checked at its first open
    FixIdleCover,   \* a tick writes a server checkpoint when what it covers changed
    FixAnchorChain, \* an anchor line older than server.sqlite's newest is looked up by its n
    FixTenantChain  \* a tenant ahead of its covered checkpoint must still hold it

\* The tenant ids in the one order Tenants::ids() answers them.
TOrder == CHOOSE s \in [1..Cardinality(Tenants) -> Tenants] :
              \A a, b \in DOMAIN s : a # b => s[a] # s[b]
NoCp == [n |-> 0, id |-> 0]
NoLine == [n |-> 0, id |-> 0]
NoTail == [cut |-> "none", n |-> 0]
NoCover == [t \in Tenants |-> NoCp]
NoSCp == [id |-> 0, n |-> 0, cover |-> NoCover, adminN |-> 0]
EmptyCat == [log |-> << >>, cps |-> << >>]
EmptySrv == [scps |-> << >>, admin |-> 0, adminCp |-> 0]

(* --algorithm AuditChain {
variables
    cat = [t \in Tenants |-> EmptyCat],   \* each tenant catalog
    srv = EmptySrv,                       \* server.sqlite
    afile = << >>,                        \* the anchor file's whole lines
    tail = NoTail,                        \* a last line with no newline
    pastT = [t \in Tenants |-> {EmptyCat}], \* every committed state: the copies a restore can use
    pastS = {EmptySrv},
    up = TRUE,                            \* the process runs
    serving = FALSE,                      \* the start's checks passed
    refused = {},                         \* Tenants.refused (in memory)
    unchecked = {},                       \* FixUnreadable: not yet checked
    nextId = 1,
    appends = 0, admins = 0, crashes = 0, restores = 0, faults = 0,
    \* Ghosts: what the properties compare the code's answers with.
    lastLine = NoLine,                    \* the newest line whose append completed
    check = [done |-> FALSE, result |-> "none", lastN |-> 0, srvN |-> 0, holds |-> TRUE],
    everRestored = FALSE,
    tickEnd = "none";

define {
    Newest(c) == IF c.cps = << >> THEN NoCp ELSE c.cps[Len(c.cps)]
    SNewest(s) == IF s.scps = << >> THEN NoSCp ELSE s.scps[Len(s.scps)]
    HasCp(c, cp) == \E j \in DOMAIN c.cps : c.cps[j] = cp
    \* server::standing (audit/server.rs:290-300) of catalog c's newest
    \* checkpoint against its covered entry cov.
    Standing(cov, c) ==
        LET mine == Newest(c) IN
        IF cov = NoCp THEN "whole"
        ELSE IF mine = NoCp THEN "behind"
        ELSE IF mine.n < cov.n THEN "behind"
        ELSE IF mine.n = cov.n /\ mine.id # cov.id THEN "differs"
        ELSE IF FixTenantChain /\ mine.n > cov.n /\ ~HasCp(c, cov) THEN "differs"
        ELSE "whole"
    InSrv(id, s) == \E i \in DOMAIN s.scps : s.scps[i].id = id
    \* server::anchor_standing (audit/server.rs:307-333); afile holds the
    \* whole lines only, so its last element is the line the code reads.
    AnchorStanding(file, s) ==
        IF file = << >> THEN "whole"
        ELSE LET L == file[Len(file)] IN
            IF L.kind = "bad" THEN "differs"
            ELSE IF s.scps = << >> THEN "behind"
            ELSE IF SNewest(s).n < L.n THEN "behind"
            ELSE IF SNewest(s).n > L.n THEN
                IF FixAnchorChain
                THEN IF L.kind = "ok" /\ InSrv(L.id, s) THEN "whole" ELSE "differs"
                ELSE "whole"
            ELSE IF L.kind = "ok" /\ L.id = SNewest(s).id THEN "whole"
            ELSE "differs"
}

macro Commit(t, ns) {
    cat[t] := ns;
    pastT[t] := pastT[t] \cup {ns};
}

\* The server: the start's checks (serve.rs, tenants/checkpoint.rs
\* audit_start), then the checkpoint job's ticks (checkpoint_tick).
process (Server = "server")
variables prev = NoSCp, cov = NoCover, made = 0, failed = 0, k = 1, line = NoLine;
{
Boot:
    await up;
    refused := {};
    unchecked := {};
StartAnchor:
    if (AnchorOn) {
        check := [done |-> TRUE,
                  result |-> AnchorStanding(afile, srv),
                  lastN |-> lastLine.n,
                  srvN |-> SNewest(srv).n,
                  holds |-> lastLine.id = 0 \/ InSrv(lastLine.id, srv)];
        if (AnchorStanding(afile, srv) # "whole") {
            \* ServeError::AuditAnchorBehind / AuditAnchorDiffers: no start.
            up := FALSE;
            goto Boot;
        };
    };
StartTenants0:
    k := 1;
StartTenants:
    while (k <= Len(TOrder)) {
        with (t = TOrder[k]) {
            either {
                if (Standing(SNewest(srv).cover[t], cat[t]) # "whole") {
                    refused := refused \cup {t};
                };
            } or {
                \* store_or_why or newest_checkpoint failed: the tenant is skipped.
                await "unreadable" \in Faults /\ faults < MaxFaults;
                faults := faults + 1;
                if (FixUnreadable /\ SNewest(srv).cover[t] # NoCp) {
                    unchecked := unchecked \cup {t};
                };
            };
        };
        k := k + 1;
    };
Serving:
    serving := TRUE;
Tick:
    while (TRUE) {
        prev := SNewest(srv);
        cov := NoCover;
        made := 0;
        failed := 0;
        k := 1;
        tickEnd := "none";
TickLog:
        while (k <= Len(TOrder)) {
            with (t = TOrder[k]) {
                if (t \in refused \/ t \in unchecked) {
                    \* store(id) answers RolledBack: the held entry is kept.
                    failed := failed + 1;
                    cov[t] := prev.cover[t];
                } else {
                    either {
                        if (Len(cat[t].log) > Newest(cat[t]).n) {
                            with (c = [n |-> Len(cat[t].log), id |-> nextId],
                                  ns = [cat[t] EXCEPT !.cps = Append(@, c)]) {
                                Commit(t, ns);
                                nextId := nextId + 1;
                                cov[t] := c;
                                made := made + 1;
                            };
                        } else {
                            cov[t] := Newest(cat[t]);
                        };
                    } or {
                        await "cpFail" \in Faults /\ faults < MaxFaults;
                        faults := faults + 1;
                        failed := failed + 1;
                        cov[t] := prev.cover[t];
                    };
                };
            };
            k := k + 1;
        };
TickAdmin:
        if (srv.admin > srv.adminCp) {
            with (ns = [srv EXCEPT !.adminCp = srv.admin]) {
                srv := ns;
                pastS := pastS \cup {ns};
            };
            made := made + 1;
        };
TickDecide:
        if (IF FixIdleCover
            THEN prev.id # 0 /\ prev.cover = cov /\ prev.adminN = srv.adminCp
            ELSE made = 0 /\ prev.id # 0) {
            tickEnd := IF failed = 0 THEN "clean" ELSE "dirty";
            goto Tick;
        } else if (cov = NoCover /\ srv.adminCp = 0) {
            tickEnd := IF failed = 0 THEN "clean" ELSE "dirty";
            goto Tick;
        };
TickServer:
        either {
            with (s = [id |-> nextId, n |-> prev.n + 1, cover |-> cov, adminN |-> srv.adminCp],
                  ns = [srv EXCEPT !.scps = Append(@, s)]) {
                srv := ns;
                pastS := pastS \cup {ns};
                nextId := nextId + 1;
                line := [n |-> s.n, id |-> s.id];
            };
        } or {
            await "srvFail" \in Faults /\ faults < MaxFaults;
            faults := faults + 1;
            tickEnd := "dirty";
            goto Tick;
        };
TickAnchor:
        if (AnchorOn) {
            either {
                if (tail.cut = "none" \/ FixTornTail) {
                    afile := Append(afile, [kind |-> "ok", n |-> line.n, id |-> line.id]);
                } else if (tail.cut = "inN") {
                    \* a fragment cut before its n ended, then this line
                    afile := Append(afile, [kind |-> "bad", n |-> 0, id |-> 0]);
                } else {
                    \* a fragment cut after its n, then this line
                    afile := Append(afile, [kind |-> "misn", n |-> tail.n, id |-> 0]);
                };
                tail := NoTail;
                lastLine := line;
            } or {
                \* write_all stopped part way: a crash, or an error the job logs.
                await "torn" \in Faults /\ faults < MaxFaults;
                faults := faults + 1;
                if (tail.cut = "none" \/ FixTornTail) {
                    either { tail := [cut |-> "inN", n |-> line.n] }
                    or { tail := [cut |-> "afterN", n |-> line.n] };
                };
            } or {
                \* the open failed: nothing written, the job logs an error.
                await "lost" \in Faults /\ faults < MaxFaults;
                faults := faults + 1;
            };
        };
        tickEnd := IF failed = 0 THEN "clean" ELSE "dirty";
    };
}

\* Requests: tenant records and admin records, while the server serves.
process (Req = "req")
{
Request:
    while (TRUE) {
        await up /\ serving;
        either {
            await appends < MaxAppends;
            with (t \in Tenants \ (refused \cup unchecked),
                  ns = [cat[t] EXCEPT !.log = Append(@, nextId)]) {
                Commit(t, ns);
                nextId := nextId + 1;
                appends := appends + 1;
            };
        } or {
            await admins < MaxAdmin;
            with (ns = [srv EXCEPT !.admin = @ + 1]) {
                srv := ns;
                pastS := pastS \cup {ns};
                admins := admins + 1;
            };
        } or {
            \* FixUnreadable: the tenant's first open checks it.
            with (t \in unchecked) {
                if (Standing(SNewest(srv).cover[t], cat[t]) # "whole") {
                    refused := refused \cup {t};
                };
                unchecked := unchecked \ {t};
            };
        };
    };
}
} *)
\* BEGIN TRANSLATION
VARIABLES cat, srv, afile, tail, pastT, pastS, up, serving, refused, 
          unchecked, nextId, appends, admins, crashes, restores, faults, 
          lastLine, check, everRestored, tickEnd, pc

(* define statement *)
Newest(c) == IF c.cps = << >> THEN NoCp ELSE c.cps[Len(c.cps)]
SNewest(s) == IF s.scps = << >> THEN NoSCp ELSE s.scps[Len(s.scps)]
HasCp(c, cp) == \E j \in DOMAIN c.cps : c.cps[j] = cp


Standing(cov, c) ==
    LET mine == Newest(c) IN
    IF cov = NoCp THEN "whole"
    ELSE IF mine = NoCp THEN "behind"
    ELSE IF mine.n < cov.n THEN "behind"
    ELSE IF mine.n = cov.n /\ mine.id # cov.id THEN "differs"
    ELSE IF FixTenantChain /\ mine.n > cov.n /\ ~HasCp(c, cov) THEN "differs"
    ELSE "whole"
InSrv(id, s) == \E i \in DOMAIN s.scps : s.scps[i].id = id


AnchorStanding(file, s) ==
    IF file = << >> THEN "whole"
    ELSE LET L == file[Len(file)] IN
        IF L.kind = "bad" THEN "differs"
        ELSE IF s.scps = << >> THEN "behind"
        ELSE IF SNewest(s).n < L.n THEN "behind"
        ELSE IF SNewest(s).n > L.n THEN
            IF FixAnchorChain
            THEN IF L.kind = "ok" /\ InSrv(L.id, s) THEN "whole" ELSE "differs"
            ELSE "whole"
        ELSE IF L.kind = "ok" /\ L.id = SNewest(s).id THEN "whole"
        ELSE "differs"

VARIABLES prev, cov, made, failed, k, line

vars == << cat, srv, afile, tail, pastT, pastS, up, serving, refused, 
           unchecked, nextId, appends, admins, crashes, restores, faults, 
           lastLine, check, everRestored, tickEnd, pc, prev, cov, made, 
           failed, k, line >>

ProcSet == {"server"} \cup {"req"}

Init == (* Global variables *)
        /\ cat = [t \in Tenants |-> EmptyCat]
        /\ srv = EmptySrv
        /\ afile = << >>
        /\ tail = NoTail
        /\ pastT = [t \in Tenants |-> {EmptyCat}]
        /\ pastS = {EmptySrv}
        /\ up = TRUE
        /\ serving = FALSE
        /\ refused = {}
        /\ unchecked = {}
        /\ nextId = 1
        /\ appends = 0
        /\ admins = 0
        /\ crashes = 0
        /\ restores = 0
        /\ faults = 0
        /\ lastLine = NoLine
        /\ check = [done |-> FALSE, result |-> "none", lastN |-> 0, srvN |-> 0, holds |-> TRUE]
        /\ everRestored = FALSE
        /\ tickEnd = "none"
        (* Process Server *)
        /\ prev = NoSCp
        /\ cov = NoCover
        /\ made = 0
        /\ failed = 0
        /\ k = 1
        /\ line = NoLine
        /\ pc = [self \in ProcSet |-> CASE self = "server" -> "Boot"
                                        [] self = "req" -> "Request"]

Boot == /\ pc["server"] = "Boot"
        /\ up
        /\ refused' = {}
        /\ unchecked' = {}
        /\ pc' = [pc EXCEPT !["server"] = "StartAnchor"]
        /\ UNCHANGED << cat, srv, afile, tail, pastT, pastS, up, serving, 
                        nextId, appends, admins, crashes, restores, faults, 
                        lastLine, check, everRestored, tickEnd, prev, cov, 
                        made, failed, k, line >>

StartAnchor == /\ pc["server"] = "StartAnchor"
               /\ IF AnchorOn
                     THEN /\ check' = [done |-> TRUE,
                                       result |-> AnchorStanding(afile, srv),
                                       lastN |-> lastLine.n,
                                       srvN |-> SNewest(srv).n,
                                       holds |-> lastLine.id = 0 \/ InSrv(lastLine.id, srv)]
                          /\ IF AnchorStanding(afile, srv) # "whole"
                                THEN /\ up' = FALSE
                                     /\ pc' = [pc EXCEPT !["server"] = "Boot"]
                                ELSE /\ pc' = [pc EXCEPT !["server"] = "StartTenants0"]
                                     /\ up' = up
                     ELSE /\ pc' = [pc EXCEPT !["server"] = "StartTenants0"]
                          /\ UNCHANGED << up, check >>
               /\ UNCHANGED << cat, srv, afile, tail, pastT, pastS, serving, 
                               refused, unchecked, nextId, appends, admins, 
                               crashes, restores, faults, lastLine, 
                               everRestored, tickEnd, prev, cov, made, failed, 
                               k, line >>

StartTenants0 == /\ pc["server"] = "StartTenants0"
                 /\ k' = 1
                 /\ pc' = [pc EXCEPT !["server"] = "StartTenants"]
                 /\ UNCHANGED << cat, srv, afile, tail, pastT, pastS, up, 
                                 serving, refused, unchecked, nextId, appends, 
                                 admins, crashes, restores, faults, lastLine, 
                                 check, everRestored, tickEnd, prev, cov, made, 
                                 failed, line >>

StartTenants == /\ pc["server"] = "StartTenants"
                /\ IF k <= Len(TOrder)
                      THEN /\ LET t == TOrder[k] IN
                                \/ /\ IF Standing(SNewest(srv).cover[t], cat[t]) # "whole"
                                         THEN /\ refused' = (refused \cup {t})
                                         ELSE /\ TRUE
                                              /\ UNCHANGED refused
                                   /\ UNCHANGED <<unchecked, faults>>
                                \/ /\ "unreadable" \in Faults /\ faults < MaxFaults
                                   /\ faults' = faults + 1
                                   /\ IF FixUnreadable /\ SNewest(srv).cover[t] # NoCp
                                         THEN /\ unchecked' = (unchecked \cup {t})
                                         ELSE /\ TRUE
                                              /\ UNCHANGED unchecked
                                   /\ UNCHANGED refused
                           /\ k' = k + 1
                           /\ pc' = [pc EXCEPT !["server"] = "StartTenants"]
                      ELSE /\ pc' = [pc EXCEPT !["server"] = "Serving"]
                           /\ UNCHANGED << refused, unchecked, faults, k >>
                /\ UNCHANGED << cat, srv, afile, tail, pastT, pastS, up, 
                                serving, nextId, appends, admins, crashes, 
                                restores, lastLine, check, everRestored, 
                                tickEnd, prev, cov, made, failed, line >>

Serving == /\ pc["server"] = "Serving"
           /\ serving' = TRUE
           /\ pc' = [pc EXCEPT !["server"] = "Tick"]
           /\ UNCHANGED << cat, srv, afile, tail, pastT, pastS, up, refused, 
                           unchecked, nextId, appends, admins, crashes, 
                           restores, faults, lastLine, check, everRestored, 
                           tickEnd, prev, cov, made, failed, k, line >>

Tick == /\ pc["server"] = "Tick"
        /\ prev' = SNewest(srv)
        /\ cov' = NoCover
        /\ made' = 0
        /\ failed' = 0
        /\ k' = 1
        /\ tickEnd' = "none"
        /\ pc' = [pc EXCEPT !["server"] = "TickLog"]
        /\ UNCHANGED << cat, srv, afile, tail, pastT, pastS, up, serving, 
                        refused, unchecked, nextId, appends, admins, crashes, 
                        restores, faults, lastLine, check, everRestored, line >>

TickLog == /\ pc["server"] = "TickLog"
           /\ IF k <= Len(TOrder)
                 THEN /\ LET t == TOrder[k] IN
                           IF t \in refused \/ t \in unchecked
                              THEN /\ failed' = failed + 1
                                   /\ cov' = [cov EXCEPT ![t] = prev.cover[t]]
                                   /\ UNCHANGED << cat, pastT, nextId, faults, 
                                                   made >>
                              ELSE /\ \/ /\ IF Len(cat[t].log) > Newest(cat[t]).n
                                               THEN /\ LET c == [n |-> Len(cat[t].log), id |-> nextId] IN
                                                         LET ns == [cat[t] EXCEPT !.cps = Append(@, c)] IN
                                                           /\ cat' = [cat EXCEPT ![t] = ns]
                                                           /\ pastT' = [pastT EXCEPT ![t] = pastT[t] \cup {ns}]
                                                           /\ nextId' = nextId + 1
                                                           /\ cov' = [cov EXCEPT ![t] = c]
                                                           /\ made' = made + 1
                                               ELSE /\ cov' = [cov EXCEPT ![t] = Newest(cat[t])]
                                                    /\ UNCHANGED << cat, pastT, 
                                                                    nextId, 
                                                                    made >>
                                         /\ UNCHANGED <<faults, failed>>
                                      \/ /\ "cpFail" \in Faults /\ faults < MaxFaults
                                         /\ faults' = faults + 1
                                         /\ failed' = failed + 1
                                         /\ cov' = [cov EXCEPT ![t] = prev.cover[t]]
                                         /\ UNCHANGED <<cat, pastT, nextId, made>>
                      /\ k' = k + 1
                      /\ pc' = [pc EXCEPT !["server"] = "TickLog"]
                 ELSE /\ pc' = [pc EXCEPT !["server"] = "TickAdmin"]
                      /\ UNCHANGED << cat, pastT, nextId, faults, cov, made, 
                                      failed, k >>
           /\ UNCHANGED << srv, afile, tail, pastS, up, serving, refused, 
                           unchecked, appends, admins, crashes, restores, 
                           lastLine, check, everRestored, tickEnd, prev, line >>

TickAdmin == /\ pc["server"] = "TickAdmin"
             /\ IF srv.admin > srv.adminCp
                   THEN /\ LET ns == [srv EXCEPT !.adminCp = srv.admin] IN
                             /\ srv' = ns
                             /\ pastS' = (pastS \cup {ns})
                        /\ made' = made + 1
                   ELSE /\ TRUE
                        /\ UNCHANGED << srv, pastS, made >>
             /\ pc' = [pc EXCEPT !["server"] = "TickDecide"]
             /\ UNCHANGED << cat, afile, tail, pastT, up, serving, refused, 
                             unchecked, nextId, appends, admins, crashes, 
                             restores, faults, lastLine, check, everRestored, 
                             tickEnd, prev, cov, failed, k, line >>

TickDecide == /\ pc["server"] = "TickDecide"
              /\ IF IF FixIdleCover
                    THEN prev.id # 0 /\ prev.cover = cov /\ prev.adminN = srv.adminCp
                    ELSE made = 0 /\ prev.id # 0
                    THEN /\ tickEnd' = (IF failed = 0 THEN "clean" ELSE "dirty")
                         /\ pc' = [pc EXCEPT !["server"] = "Tick"]
                    ELSE /\ IF cov = NoCover /\ srv.adminCp = 0
                               THEN /\ tickEnd' = (IF failed = 0 THEN "clean" ELSE "dirty")
                                    /\ pc' = [pc EXCEPT !["server"] = "Tick"]
                               ELSE /\ pc' = [pc EXCEPT !["server"] = "TickServer"]
                                    /\ UNCHANGED tickEnd
              /\ UNCHANGED << cat, srv, afile, tail, pastT, pastS, up, serving, 
                              refused, unchecked, nextId, appends, admins, 
                              crashes, restores, faults, lastLine, check, 
                              everRestored, prev, cov, made, failed, k, line >>

TickServer == /\ pc["server"] = "TickServer"
              /\ \/ /\ LET s == [id |-> nextId, n |-> prev.n + 1, cover |-> cov, adminN |-> srv.adminCp] IN
                         LET ns == [srv EXCEPT !.scps = Append(@, s)] IN
                           /\ srv' = ns
                           /\ pastS' = (pastS \cup {ns})
                           /\ nextId' = nextId + 1
                           /\ line' = [n |-> s.n, id |-> s.id]
                    /\ pc' = [pc EXCEPT !["server"] = "TickAnchor"]
                    /\ UNCHANGED <<faults, tickEnd>>
                 \/ /\ "srvFail" \in Faults /\ faults < MaxFaults
                    /\ faults' = faults + 1
                    /\ tickEnd' = "dirty"
                    /\ pc' = [pc EXCEPT !["server"] = "Tick"]
                    /\ UNCHANGED <<srv, pastS, nextId, line>>
              /\ UNCHANGED << cat, afile, tail, pastT, up, serving, refused, 
                              unchecked, appends, admins, crashes, restores, 
                              lastLine, check, everRestored, prev, cov, made, 
                              failed, k >>

TickAnchor == /\ pc["server"] = "TickAnchor"
              /\ IF AnchorOn
                    THEN /\ \/ /\ IF tail.cut = "none" \/ FixTornTail
                                     THEN /\ afile' = Append(afile, [kind |-> "ok", n |-> line.n, id |-> line.id])
                                     ELSE /\ IF tail.cut = "inN"
                                                THEN /\ afile' = Append(afile, [kind |-> "bad", n |-> 0, id |-> 0])
                                                ELSE /\ afile' = Append(afile, [kind |-> "misn", n |-> tail.n, id |-> 0])
                               /\ tail' = NoTail
                               /\ lastLine' = line
                               /\ UNCHANGED faults
                            \/ /\ "torn" \in Faults /\ faults < MaxFaults
                               /\ faults' = faults + 1
                               /\ IF tail.cut = "none" \/ FixTornTail
                                     THEN /\ \/ /\ tail' = [cut |-> "inN", n |-> line.n]
                                             \/ /\ tail' = [cut |-> "afterN", n |-> line.n]
                                     ELSE /\ TRUE
                                          /\ tail' = tail
                               /\ UNCHANGED <<afile, lastLine>>
                            \/ /\ "lost" \in Faults /\ faults < MaxFaults
                               /\ faults' = faults + 1
                               /\ UNCHANGED <<afile, tail, lastLine>>
                    ELSE /\ TRUE
                         /\ UNCHANGED << afile, tail, faults, lastLine >>
              /\ tickEnd' = (IF failed = 0 THEN "clean" ELSE "dirty")
              /\ pc' = [pc EXCEPT !["server"] = "Tick"]
              /\ UNCHANGED << cat, srv, pastT, pastS, up, serving, refused, 
                              unchecked, nextId, appends, admins, crashes, 
                              restores, check, everRestored, prev, cov, made, 
                              failed, k, line >>

Server == Boot \/ StartAnchor \/ StartTenants0 \/ StartTenants \/ Serving
             \/ Tick \/ TickLog \/ TickAdmin \/ TickDecide \/ TickServer
             \/ TickAnchor

Request == /\ pc["req"] = "Request"
           /\ up /\ serving
           /\ \/ /\ appends < MaxAppends
                 /\ \E t \in Tenants \ (refused \cup unchecked):
                      LET ns == [cat[t] EXCEPT !.log = Append(@, nextId)] IN
                        /\ cat' = [cat EXCEPT ![t] = ns]
                        /\ pastT' = [pastT EXCEPT ![t] = pastT[t] \cup {ns}]
                        /\ nextId' = nextId + 1
                        /\ appends' = appends + 1
                 /\ UNCHANGED <<srv, pastS, refused, unchecked, admins>>
              \/ /\ admins < MaxAdmin
                 /\ LET ns == [srv EXCEPT !.admin = @ + 1] IN
                      /\ srv' = ns
                      /\ pastS' = (pastS \cup {ns})
                      /\ admins' = admins + 1
                 /\ UNCHANGED <<cat, pastT, refused, unchecked, nextId, appends>>
              \/ /\ \E t \in unchecked:
                      /\ IF Standing(SNewest(srv).cover[t], cat[t]) # "whole"
                            THEN /\ refused' = (refused \cup {t})
                            ELSE /\ TRUE
                                 /\ UNCHANGED refused
                      /\ unchecked' = unchecked \ {t}
                 /\ UNCHANGED <<cat, srv, pastT, pastS, nextId, appends, admins>>
           /\ pc' = [pc EXCEPT !["req"] = "Request"]
           /\ UNCHANGED << afile, tail, up, serving, crashes, restores, faults, 
                           lastLine, check, everRestored, tickEnd, prev, cov, 
                           made, failed, k, line >>

Req == Request

Next == Server \/ Req

Spec == Init /\ [][Next]_vars

\* END TRANSLATION

(***************************************************************************)
(* The environment: a stop at any step, a start, and a restore of one     *)
(* tenant catalog or of server.sqlite from any copy it had before, made    *)
(* while the process is down.                                              *)
(***************************************************************************)
Volatile == <<serving, refused, unchecked, prev, cov, made, failed, k, line, tickEnd>>
Durable == <<cat, srv, afile, tail, pastT, pastS>>
Ghost == <<nextId, appends, admins, crashes, restores, faults, lastLine, check, everRestored>>

Crash ==
    /\ up
    /\ crashes < MaxCrashes
    /\ crashes' = crashes + 1
    /\ up' = FALSE
    /\ serving' = FALSE
    /\ refused' = {}
    /\ unchecked' = {}
    /\ pc' = [pc EXCEPT !["server"] = "Boot"]
    /\ prev' = NoSCp /\ cov' = NoCover /\ made' = 0 /\ failed' = 0 /\ k' = 1
    /\ line' = NoLine /\ tickEnd' = "none"
    /\ UNCHANGED Durable
    /\ UNCHANGED <<nextId, appends, admins, restores, faults, lastLine, check, everRestored>>

Restart ==
    /\ ~up
    /\ up' = TRUE
    /\ UNCHANGED <<pc, Volatile, Durable, Ghost>>

Restore ==
    /\ ~up
    /\ restores < MaxRestores
    /\ restores' = restores + 1
    /\ everRestored' = TRUE
    /\ \/ \E t \in Tenants : \E S \in pastT[t] :
            /\ S # cat[t]
            /\ cat' = [cat EXCEPT ![t] = S]
            /\ UNCHANGED srv
       \/ \E S \in pastS :
            /\ S # srv
            /\ srv' = S
            /\ UNCHANGED cat
    /\ UNCHANGED <<up, pc, Volatile, afile, tail, pastT, pastS>>
    /\ UNCHANGED <<nextId, appends, admins, crashes, faults, lastLine, check>>

FullNext == Next \/ Crash \/ Restart \/ Restore
FullSpec == Init /\ [][FullNext]_vars

(***************************************************************************)
(* Properties. README.md traces each to the code.                          *)
(***************************************************************************)
Serves == up /\ serving
Checked(t) == t \notin refused \cup unchecked
\* The catalog still holds every checkpoint of it that a server checkpoint
\* in server.sqlite covers.
HoldsCovered(t) ==
    \A i \in DOMAIN srv.scps :
        LET c == srv.scps[i].cover[t] IN
        c = NoCp \/ \E j \in DOMAIN cat[t].cps : cat[t].cps[j] = c

\* P1: a rolled-back tenant is never served.
RolledBackNeverServed == Serves => \A t \in Tenants : Checked(t) => HoldsCovered(t)

\* P2: a tenant that is not rolled back is never refused.
NoFalseRefusal == Serves => \A t \in refused : ~HoldsCovered(t)

\* P3: with no restore, a crash or fault at any step never refuses the
\* start or a tenant.
CrashNeverLooksRolledBack ==
    ~everRestored => (refused = {} /\ check.result \in {"none", "whole"})

\* P4: the anchor check is exact: behind exactly when the newest line
\* written is past server.sqlite's newest, whole exactly when server.sqlite
\* holds that line's server checkpoint.
AnchorCheckExact ==
    check.done =>
        /\ (check.result = "behind") <=> (check.lastN > check.srvN)
        /\ (check.result = "whole") <=> check.holds

\* P5: a server.sqlite that lacks a server checkpoint the anchor holds is
\* never served.
ServerRollbackNeverServed ==
    (Serves /\ AnchorOn) => (lastLine.id = 0 \/ InSrv(lastLine.id, srv))

\* P6: a tick that ended with no failure leaves every served tenant's
\* newest checkpoint covered (the design: at most one interval uncovered).
CoveredAfterCleanTick ==
    (pc["server"] = "Tick" /\ tickEnd = "clean") =>
        \A t \in Tenants : Checked(t) => SNewest(srv).cover[t] = Newest(cat[t])

TypeOK ==
    /\ up \in BOOLEAN /\ serving \in BOOLEAN
    /\ refused \subseteq Tenants /\ unchecked \subseteq Tenants
    /\ tail.cut \in {"none", "inN", "afterN"}
    /\ check.result \in {"none", "whole", "behind", "differs"}

(***************************************************************************)
(* Witnesses: each must be VIOLATED, which shows the passing run reaches   *)
(* the state it names.                                                     *)
(***************************************************************************)
NeverRefusesATenant == ~(Serves /\ refused # {})
NeverRefusesTheStart == ~(check.result = "behind")
NeverTwoServerCheckpoints == ~(Len(srv.scps) >= 2 /\ \A t \in Tenants : cat[t].cps # << >>)
NeverServesAfterARestore == ~(Serves /\ everRestored /\ \E t \in Tenants : cat[t].cps # << >>)
NeverAnAnchorLine == ~(Len(afile) >= 2)
=============================================================================
