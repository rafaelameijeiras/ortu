#!/usr/bin/env python3
"""Open an Ortu backup that was exported with a password, outside the app.

    pip install argon2-cffi cryptography
    python3 scripts/open-backup.py backup.json            # counts only
    python3 scripts/open-backup.py backup.json --show     # print the entries
    python3 scripts/open-backup.py backup.json -o out.json

The password is asked for without echo; set ORTU_BACKUP_PASSWORD to give it
another way (it then stays in the environment of the process).

Entries that were sealed in the app are in clear inside the file, so what this
prints or writes holds your secrets in clear: treat it as sensitive and delete
it when done. With -o the file is written readable only by you.

The format is documented in docs/CONFIGURATION.md ("Password-protected backups"):
a JSON header and the data in base64, sealed with AES-256-GCM under a key made
by Argon2id from the password. A backup exported without a password is plain
JSON and needs none of this.
"""

import argparse
import base64
import getpass
import json
import os
import sys

try:
    from argon2.low_level import Type, hash_secret_raw
    from cryptography.exceptions import InvalidTag
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
except ImportError:
    sys.exit("Missing libraries. Install them with: pip install argon2-cffi cryptography")

AAD = b"ortu-backup-v1"
# The same limits as the app: a file is not trusted to ask for any amount of memory or time.
MEMORY_KIB = range(8_192, 262_145)
ITERATIONS = range(1, 11)
PARALLELISM = range(1, 9)


def fail(message):
    sys.exit(f"error: {message}")


def read_header(path):
    try:
        with open(path, encoding="utf-8") as handle:
            header = json.load(handle)
    except (OSError, ValueError) as error:
        fail(f"cannot read {path}: {error}")
    if not isinstance(header, dict) or header.get("ortu_backup") != "encrypted":
        fail("this file is not a protected Ortu backup (a plain backup is already readable JSON)")
    if header.get("version") != 1:
        fail("this backup comes from a newer version of Ortu")
    if header.get("kdf") != "argon2id":
        fail("the file asks for settings this script does not accept")
    return header


def number(header, name, allowed):
    value = header.get(name)
    if not isinstance(value, int) or isinstance(value, bool) or value not in allowed:
        fail("the file asks for settings this script does not accept")
    return value


def field(header, name):
    try:
        return base64.b64decode(header[name], validate=True)
    except (KeyError, TypeError, ValueError):
        fail(f"the file is damaged: bad or missing {name}")


def decrypt(header, password):
    memory = number(header, "memory_kib", MEMORY_KIB)
    iterations = number(header, "iterations", ITERATIONS)
    parallelism = number(header, "parallelism", PARALLELISM)
    salt, nonce, data = field(header, "salt"), field(header, "nonce"), field(header, "data")
    if len(nonce) != 12 or len(salt) < 8:
        fail("the file is damaged")
    key = hash_secret_raw(
        password.encode("utf-8"),
        salt,
        time_cost=iterations,
        memory_cost=memory,
        parallelism=parallelism,
        hash_len=32,
        type=Type.ID,
    )
    try:
        return AESGCM(key).decrypt(nonce, data, AAD).decode("utf-8")
    except (InvalidTag, UnicodeDecodeError):
        fail("wrong password, or the file is damaged")


def show(backup):
    groups = {g.get("name"): g for g in backup.get("groups", [])}
    for item in backup.get("history", []):
        label = item.get("description") or ""
        names = ", ".join(item.get("groups") or [])
        flags = " [secret]" if item.get("is_sensitive") else ""
        print("-" * 60)
        print(f"{item.get('created_at', '')}  {item.get('content_type', '')}{flags}")
        if label:
            print(f"label : {label}")
        if names:
            secure = [n for n in item.get("groups", []) if groups.get(n, {}).get("is_secure")]
            print(f"groups: {names}" + (f"  (secure: {', '.join(secure)})" if secure else ""))
        print(item.get("raw_content", ""))


def main():
    parser = argparse.ArgumentParser(description="Open an Ortu backup exported with a password.")
    parser.add_argument("file", help="the backup (.json)")
    parser.add_argument("--show", action="store_true", help="print every entry, secrets included")
    parser.add_argument("-o", "--output", help="write the decrypted JSON here (mode 600)")
    args = parser.parse_args()

    header = read_header(args.file)
    password = os.environ.get("ORTU_BACKUP_PASSWORD") or getpass.getpass("Backup password: ")
    if not password:
        fail("the password is empty")
    plain = decrypt(header, password)
    try:
        backup = json.loads(plain)
    except ValueError:
        fail("the file opened but is not a backup")

    if args.output:
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL
        try:
            descriptor = os.open(args.output, flags, 0o600)
        except OSError as error:
            fail(f"cannot create {args.output}: {error}")
        with os.fdopen(descriptor, "w", encoding="utf-8") as out:
            out.write(plain)
        print(f"written to {args.output}", file=sys.stderr)
    if args.show:
        show(backup)
    print(
        f"{len(backup.get('history', []))} entries, {len(backup.get('groups', []))} groups",
        file=sys.stderr,
    )


if __name__ == "__main__":
    main()
