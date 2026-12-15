+++
title = "alg-none"
template = "problem.html"
[extra]
status = 422
problem_title = "A signature's alg is none"
+++

## When

A signature names the algorithm `none`, in any case of its letters, and the vCon it signs says `"vcon": "0.5.0"`. Section 6.2.2 of [draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/) forbids it: such a JWS is not signed.

A vCon that does not say its version is refused with this type when the signature has no `protected` member either, so that it meets neither version of the draft.

## What to do

Sign the vCon with a real algorithm; the vCon draft recommends `RS256`. A `0.4.0` vCon that was written with `none` is signed again to become `0.5.0`, as Appendix A.1 of the draft says.
