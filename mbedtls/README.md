# Mbed TLS

The library behind `https://` in `std.http`. `build.rs` compiles it into an object inside `dif`; only
programs that use `std.http` link that object. Nobody has to install anything.

- version: 4.1.2, a branch with support until March 2029
- origin: <https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-4.1.2/mbedtls-4.1.2.tar.bz2>
- sha256: `392215e5e4846df04e2f4c4516079303bd73edde837d8f3e68fb4d4d7ddf0126`
- licence: Apache-2.0, one of the two that the library offers; the text is in `src/LICENSE`

| | |
|---|---|
| `src/` | the files of the archive that `dif` needs, unchanged; never edit them |
| `tls_config.h`, `crypto_config.h` | what of the library is compiled |
| `../rt/dif_tls.c` | our side: certificates of this computer, handshake, reading and writing |
| `update.sh` | fills `src/` from an archive, after a check of its sha256 |

Compiled in: TLS 1.2 and 1.3 as a client, ECDHE with x25519, secp256r1 and secp384r1, certificates with
RSA and ECDSA, AES-GCM and ChaCha20-Poly1305. Left out: servers, DTLS, TLS 1.1 and older, key exchange
without forward secrecy, CBC and CCM, secp521r1, certificates for the client, session tickets, early
data, renegotiation, revocation lists.

## Another version

1. Take the archive and its sha256 from the page of the release. Compare the sum with a second source,
   for example a distribution that packages the same version.
2. Write version, origin and sha256 into this file.
3. `nix develop --command mbedtls/update.sh <archive>`
4. Read `ChangeLog` of the archive for changed defaults, run all tests, and commit `src/` on its own.

## A security advisory

They appear at <https://mbed-tls.readthedocs.io/en/latest/security-advisories/> and as releases of the
library on GitHub.

1. Is the code compiled in? Most advisories name an option or a file: see the two configurations.
2. If so: update as above and release a new version of `dif` at once.
3. A program carries the library inside it. So the notes of the release say that every program with
   `https://` has to be built again with the new `dif`. `dif run` does that by itself.
