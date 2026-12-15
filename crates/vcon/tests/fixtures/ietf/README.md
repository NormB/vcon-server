# IETF vCon examples

These examples were taken from IETF Internet-Draft
[draft-ietf-vcon-vcon-core-04](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/04/),
Appendix A. Please reproduce this note if possible.

| File | Draft section | Form |
| --- | --- | --- |
| `ab_call_ext_rec.vcon` | A.4 Two Party Call vCon With Externally Referenced Recording | unsigned |
| `ab_call_ext_rec_signed.vcon` | A.6 Signed vCon | signed (JWS) |
| `ab_call_ext_rec_encrypted.vcon` | A.7 Encrypted vCon | encrypted (JWE) |
| `ab_call_ext_rec_redacted.vcon` | A.8 Redacted vCon | unsigned |
| `ab_call_ext_rec_amended.vcon` | A.9 Amended Signed vCon | unsigned |

They are the unformatted versions the draft links to, downloaded unchanged
from the vCon working group's repository at commit
`02b4beb71fa4615ac1f78650a67036ce465a82c9`:
<https://github.com/ietf-wg-vcon/draft-ietf-vcon-vcon-core/tree/02b4beb71fa4615ac1f78650a67036ce465a82c9/examples>.
Apart from whitespace, each is identical to the JSON printed in the draft.

The signed and the encrypted one repeat header parameters with one value:
`ab_call_ext_rec_signed.vcon` has `alg` and `x5c` in both headers of its
signature, and `ab_call_ext_rec_encrypted.vcon` has `enc` in three headers.
Appendix A.1 of draft -05 lets a reader take such a 0.4.0 vCon, and this
reader takes the signed one. It refuses the encrypted one: the version of
the vCon inside cannot be read, so an encrypted vCon is held to section 6.3
of draft -05, which forbids a parameter in more than one header.

## Examples of draft -05

The directory `core-05/` holds examples of
[draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/),
Appendix B. Please reproduce this note if possible.

| File | Draft section | Form |
| --- | --- | --- |
| `core-05/ab_call_int_rec.vcon` | B.1 Two Party Call vCon With Inline Recording | unsigned |
| `core-05/ab_call_ext_rec.vcon` | B.4 Two Party Call vCon With Externally Referenced Recording | unsigned |
| `core-05/ab_call_ext_rec_signed.vcon` | B.6 Signed vCon | signed (JWS) |
| `core-05/ab_call_ext_rec_encrypted.vcon` | B.7 Encrypted vCon | encrypted (JWE) |
| `core-05/ab_call_ext_rec_redacted.vcon` | B.8 Redacted vCon | unsigned |
| `core-05/ab_call_ext_rec_amended.vcon` | B.9 Amended Signed vCon | unsigned |

They are the unformatted versions that draft links to, downloaded unchanged
at the commit tagged `draft-ietf-vcon-vcon-core-05`,
`61edfa1de595b62ca73d8f55f595f18f7fe1de80`:
<https://github.com/ietf-wg-vcon/draft-ietf-vcon-vcon-core/tree/61edfa1de595b62ca73d8f55f595f18f7fe1de80/examples>.
`crates/vcon/tests/write_examples.rs` builds B.1, B.4, B.8 and B.9 with
`vcon::write` and compares each with its file, value for value.

The reader takes the signed and the encrypted one: `alg` is in the protected
header of the signature
and `x5c` in its `header`; `alg` and `enc` are in the protected header of
the encrypted vCon.

JSON in IETF documents is a Code Component under the IETF Trust Legal
Provisions, licensed under the Revised BSD License in `LICENSE`.

The phone numbers in these examples are the draft authors' illustrative
values. They are the only numbers outside the reserved test ranges that the
repository's hooks allow, and only in this directory.
