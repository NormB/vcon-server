+++
title = "bad-party"
template = "problem.html"
[extra]
status = 422
problem_title = "A party is not well formed"
+++

## When

A member of a Party Object is not as the draft has it: `tel`, `sip`, `stir`, `mailto`, `name`, `did`, `validation`, `gmlpos`, `uuid`, `type`, `org` or `dept` is not a string, `did` is not a DID, or `civicaddress` is not an object of strings whose names are in lower case.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Write the member as section 4.4 of draft-ietf-vcon-vcon-core-05 has it. A party that is not known is the empty object.
