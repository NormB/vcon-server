/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Json

/-!
# JSON text of a value

Used by the oracle only; nothing is proved of it. Strings the model writes
hold no control character; the two characters JSON must escape are escaped,
and a character outside ASCII is written as it is, in UTF-8.
-/

namespace VconCore05

def escape (s : String) : String :=
  s.foldl (fun acc c =>
    if c = '"' then acc ++ "\\\"" else if c = '\\' then acc ++ "\\\\" else acc.push c) ""

mutual
  def Json.render : Json → String
    | .null => "null"
    | .bool true => "true"
    | .bool false => "false"
    | .num n => toString n
    | .str s => "\"" ++ escape s ++ "\""
    | .arr xs => "[" ++ renderItems xs ++ "]"
    | .obj kvs => "{" ++ renderMembers kvs ++ "}"
  def renderItems : List Json → String
    | [] => ""
    | [x] => x.render
    | x :: r => x.render ++ "," ++ renderItems r
  def renderMembers : List (String × Json) → String
    | [] => ""
    | [(k, v)] => "\"" ++ escape k ++ "\":" ++ v.render
    | (k, v) :: r => "\"" ++ escape k ++ "\":" ++ v.render ++ "," ++ renderMembers r
end

end VconCore05
