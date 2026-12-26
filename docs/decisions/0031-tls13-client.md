# 0031: A TLS 1.3 client written from scratch

## Status
Accepted (roadmap phase E, step 17; 0.41.0). The client side only: `http`
fetches `https://` URLs. Tested on the host against OpenSSL and in QEMU
against a Python/OpenSSL server. Not yet tried against many real sites from
a real machine, and the server side (httpd over https) is not done, so the
step is not complete.

## Context
The system could only speak plain HTTP. Talking to a model API directly
(step 18), downloading packages and opening real sites all need TLS. The
options were a reviewed `no_std` library or our own. The person chose to
write it from scratch, in `crates/tls`, with no code copied (GPL or other).

## Decision
- **Scope:** TLS 1.3 only (RFC 8446), client only. Suites
  TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384,
  TLS_CHACHA20_POLY1305_SHA256; key exchange X25519 only (a server that
  wants another group sends HelloRetryRequest, which ends the connection).
  No resumption, no 0-RTT, no client certificates. SNI and ALPN
  (http/1.1) are sent. TLS 1.2 is not offered: a server that only speaks
  1.2 is refused.
- **Sans-I/O.** `Client` takes received bytes and gives bytes to send; the
  program owns the socket. The same code runs in tests on the Mac against
  `openssl s_server` and inside the system.
- **Cryptography** (part 1): SHA-256/384/512, HMAC, HKDF, X25519,
  ChaCha20-Poly1305, AES-GCM, checked against Python's hashlib and the
  host's libcrypto (scripts/make-tls-vectors.py).
- **Certificates** (part 3): a strict DER reader; X.509 v3 with
  basicConstraints (cA, path length), keyUsage (keyCertSign for CAs),
  extendedKeyUsage (serverAuth or any), subjectAltName (DNS names with one
  leading wildcard label at most, and IPv4 addresses); validity dates
  against the wall clock; unknown critical extensions refused. Signatures:
  RSA PKCS#1 v1.5 and PSS (2048 to 8192 bits) and ECDSA P-256/P-384, on
  our own big-number code (Montgomery form; verification only, so no
  secret is involved and constant time is not needed). Certificates
  signed with SHA-1 or other unsupported algorithms can be read (old
  roots) but never verify.
- **No way to skip verification.** The `Verifier` that accepts anything
  exists only in `#[cfg(test)]`. `http --cacert FILE` *adds* roots for one
  command (used by the QEMU test); it does not turn checking off.
- **Roots:** Mozilla's list as extracted by curl
  (https://curl.se/ca/cacert.pem), checked against curl's published
  SHA-256, kept in `assets/ca/cacert.pem` and installed as
  `/etc/ssl/cert.pem`. `scripts/update-ca.sh` refreshes it. Test roots
  never enter it (a test checks this).

## Consequences
- Anyone on the path can no longer read or change what `http` fetches
  from an `https://` URL, provided the clock is right: a wrong clock makes
  valid certificates look expired (or expired ones valid).
- No revocation checking (OCSP, CRLs). Like most clients, we rely on
  short certificate lifetimes; refreshing the root list is manual.
- Next: the Assistant talks to the model API directly over https
  (step 18), then Wi-Fi (reuses this cryptography).
