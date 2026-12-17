+++
title = "bad-extensions"
template = "problem.html"
[extra]
status = 422
problem_title = "extensions does not list what the vCon uses"
+++

## When

`extensions` is not an array of strings, a name in `critical` is not also in `extensions`, or the vCon uses a value that only an extension can define, such as a dialog `type` or an `encoding` the draft does not have, or has a member no draft defines, and `extensions` names no extension (rule `4.1.3-members`); or a member no draft defines has an upper-case letter in its name, as a camel case name or a defined name but for case has (rule `2.5-member-name`); or a name in `extensions` or `critical` is not a token, or two names in `extensions` are the same but for case (rule `4.1.3-names`).

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

List in `extensions` the name of every extension the vCon uses, and in `critical` only names that `extensions` has. Name an extension's members in snake case, with no upper-case letter. A tenant whose producers cannot yet list their extensions sets `unlisted_members` to `accept`, which stores such a vCon with a warning; see [members no draft defines](@/docs/storing-vcons.md#members-no-draft-defines).
