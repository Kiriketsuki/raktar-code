# Static AWS-LC for Raktar Code

Run the bootstrap from the repository root before you build or test a package that uses `raktar_crypto`.
Use Python 3.10 or later, CMake, curl and tar.

On Linux x64, install GCC, G++ and Make.
Use Ubuntu 22.04 for release builds.
The link check rejects binaries that need a GLIBC version above 2.35.

```sh
python3 blood/raktar_crypto/bootstrap.py --prove
```

On Windows x64, open an x64 Developer PowerShell with MSVC and Ninja.
The bootstrap downloads NASM 2.16.03 and checks its SHA-256 before use.

```powershell
python blood/raktar_crypto/bootstrap.py --prove
```

The bootstrap builds static Release archives for libcrypto and libssl.
It uses the assembly files from the source archive.
The Windows build selects the static MSVC runtime.
Use `--jobs N` to change the default of two build jobs.

## Source and cache

| Input | Pin |
| --- | --- |
| [AWS-LC release](https://github.com/aws/aws-lc/releases/tag/v5.19.0) | `v5.19.0` |
| Commit | `99ba05918ab9a80159d7404f8aefc2c21fb668ed` |
| [Source archive](https://codeload.github.com/aws/aws-lc/tar.gz/99ba05918ab9a80159d7404f8aefc2c21fb668ed) SHA-256 | `7580d3eae309b7215d3b73ac91f305c18bb87d82d854ed5b0846ad8e757b3e6e` |
| NASM archive SHA-256 | `3ee4782247bcb874378d02f7eab4e294a84d3d15f3f6ee2de2f47a46aa7226e6` |

The bootstrap checks the source archive before extraction.
It compares the source license with the [packaged notice](../../packaging/licenses/aws-lc.txt).
The packager appends this notice to `THIRD-PARTY-LICENSES.txt` in each flat archive.

The generated `aws-lc` directory holds the headers, both archives and a build record.
Use `--verify` to check the recorded hashes without a download.
Remove only this generated directory to rebuild after a pin or toolchain change.

CI keys the cache by target, architecture, bootstrap contents and license.
Each shard checks the restored files before it runs Blood.
The link test checks the library version and creates a TLS context with both archives.
CI also checks the server for shared crypto libraries.

## Native boundary

Only `raktar_crypto` binds these ten C symbols.
The workspace checks reject exact names and wildcard prefixes that grant these symbols to another package.
They check the private service signatures and reject direct `std.crypto` references across the workspace.
Callers request the `Crypto` bundle.
The application and test entry points provide it.
The message and core packages keep empty capabilities and no native calls.

| Operations | Symbols |
| --- | --- |
| SHA-256, HMAC-SHA256 and byte comparison | `rk_sha256`, `rk_hmac_sha256`, `rk_ct_equal` |
| AES-256-GCM encryption and authentication | `rk_aes_256_gcm_seal`, `rk_aes_256_gcm_open` |
| P-256 scalar validation, public key derivation and point validation | `rk_p256_scalar`, `rk_p256_derive`, `rk_p256_point` |
| ES256 signing and verification | `rk_es256_sign`, `rk_es256_verify` |

The shim passes fixed-width scalars to AWS-LC for validation before multiplication or signing.
It accepts only uncompressed P-256 points and 64-byte JOSE signatures.
It compares equal-length inputs with `CRYPTO_memcmp`.
Lengths are public.
Callers must clear their private keys after use.

Use a 32-byte key and a unique 12-byte nonce for each call to `aes_gcm_seal` under that key.
The result contains the ciphertext followed by a 16-byte tag.
Pass the same nonce and associated data to `aes_gcm_open`.
If authentication fails, the adapter clears the output and returns `OpenFailed`.
Clear the plaintext after use.
The [AES tests](aes_gcm_tests.blood) include [NIST GCM-AES256 example five](https://csrc.nist.gov/CSRC/media/Projects/Cryptographic-Standards-and-Guidelines/documents/examples/AES_GCM.pdf).

If AWS-LC cannot compute an HMAC, issuance returns a typed error and verification fails.
The shell reports the signing failure before it starts the local server or sends a launch message.

The product links libcrypto under a distinct name to prevent a fallback to system OpenSSL.
The transport links libssl and the same static libcrypto archive.
