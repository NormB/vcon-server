# A vCon as sipnab signs it

`call_signed.vcon` is a signed vCon as [sipnab](https://sipnab.com/) 0.5.292
writes one with a `sign_only` rule: a vCon of syntax 0.4.0 in a JWS whose
protected header holds `alg` alone, with `x5c` and `uuid` in the signature's
`header`. The reader's tests keep it, so that a change to what the reader
checks does not turn away what sipnab sends.

How it was made:

1. sipnab 0.5.292 read its own sample capture
   `tests/pcap-samples/sip-rtp-g711.pcap` and wrote the call with a
   `sign_only` rule, signing `RS256` with the vCon working group's test key
   `fake_grp.key`. That key is published for the draft's examples; never use
   it for anything else.
2. In the payload, the capture's two private addresses were replaced by
   addresses of RFC 5737 and the capturing host's name by `node-1`.
3. The changed payload was signed again with the same key, in the same
   layout. `RS256` gives one signature for one input, and the same steps
   applied to sipnab's own payload give sipnab's file byte for byte.

The certificates in `x5c` are the working group's test chain, the one in
the IETF examples of `../ietf/`.
