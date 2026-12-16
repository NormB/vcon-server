/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Gen
import VconCore05.GenMigrate

/-!
# The oracle

Prints a vector file: one JSON object a line.

    lake exe oracle > vectors/core-05.jsonl
    lake exe oracle migrate > vectors/migrate.jsonl

With no argument, the first line names the draft, the extensions the model's
reader supports, the number of vectors and the rule ids; each line after it
is a vCon with the model's verdict (`VconCore05.Gen.judge`).

With `migrate`, each line after the first is a 0.4.0 vCon with what the
model's migration makes of it (`VconCore05.GenMigrate.judge`).
-/

open VconCore05

def main (args : List String) : IO UInt32 := do
  let out ← IO.getStdout
  match args with
  | [] =>
    out.putStrLn Gen.header.render
    let mut id := 0
    for v in Gen.vectors do
      out.putStrLn (Gen.judge id v).render
      id := id + 1
    return 0
  | ["migrate"] =>
    out.putStrLn GenMigrate.header.render
    let mut id := 0
    for v in GenMigrate.vectors do
      out.putStrLn (GenMigrate.judge id v).render
      id := id + 1
    return 0
  | _ =>
    IO.eprintln "usage: oracle [migrate]"
    return 2
