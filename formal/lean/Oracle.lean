/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Gen

/-!
# The oracle

Prints the vector file: one JSON object a line. The first line names the
draft, the extensions the model's reader supports, the number of vectors and
the rule ids; each line after it is a vCon with the model's verdict
(`VconCore05.Gen.judge`).

    lake exe oracle > vectors/core-05.jsonl
-/

open VconCore05 VconCore05.Gen

def main : IO Unit := do
  let out ← IO.getStdout
  out.putStrLn header.render
  let mut id := 0
  for v in vectors do
    out.putStrLn (judge id v).render
    id := id + 1
