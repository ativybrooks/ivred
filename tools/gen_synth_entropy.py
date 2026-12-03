"""Generate text documents for tuning the high-entropy detector (M7).

Writes two folders under out_dir (default test-data/synth-entropy,
git-ignored):

  secrets/  documents with random secrets that have NO known prefix
            (base62, base64, hex and url-safe tokens, 16-64 characters) in
            realistic places: .env and config files, JSON, YAML, shell
            exports, Authorization headers, URL query parameters, prose;
            and people's random passwords (10-16 characters with symbols)
            in prose with no label, which the detector is not expected to
            find (reported separately).
            Truth beside each file, category "entropy", byte ranges.
  normal/   documents with no secrets at all, full of things that look
            random but aren't: identifiers, file paths, URLs, UUIDs, git
            and sha256 hashes, package-lock integrity values, data: URIs
            with base64 images, CSS, log lines, version strings, order and
            invoice numbers, prose. Anything flagged here is a false
            positive. Truth files list no secrets.

Usage:  python tools/gen_synth_entropy.py [out_dir] [--secrets N] [--normal N] [--seed S]

All values come from random number generators and Faker; none is a real
credential or belongs to a real person.
"""

import argparse
import base64
import hashlib
import json
import random
import string
import uuid
from pathlib import Path

from faker import Faker

B62 = string.ascii_letters + string.digits
URLSAFE = B62 + "-_"


def rand(rng, alphabet, n):
    return "".join(rng.choice(alphabet) for _ in range(n))


def secret_value(rng):
    kind = rng.choice(["base62", "base64", "hex", "urlsafe"])
    if kind == "base62":
        return kind, rand(rng, B62, rng.randint(20, 48))
    if kind == "base64":
        return kind, base64.b64encode(bytes(rng.getrandbits(8) for _ in range(rng.choice([24, 32, 48])))).decode()
    if kind == "hex":
        return kind, rand(rng, "0123456789abcdef", rng.choice([32, 48, 64]))
    return kind, rand(rng, URLSAFE, rng.randint(20, 43))


def short_secret(rng):
    return "base62", rand(rng, B62, rng.randint(16, 19))


def password(rng):
    """A person's random password: 10-16 characters, with symbols."""
    while True:
        pw = rand(rng, B62 + "!@#$%&*?", rng.randint(10, 16))
        if any(c in "!@#$%&*?" for c in pw) and any(c.isdigit() for c in pw):
            return "password", pw


def secret_doc(fake, rng):
    """[(text, None) | (text, kind)] parts."""
    parts = []

    def line(prefix, value_kind=None, suffix="\n"):
        kind, value = value_kind or secret_value(rng)
        parts.append((prefix, None))
        parts.append((value, kind))
        parts.append((suffix, None))

    def plain(text):
        parts.append((text, None))

    style = rng.choice(["env", "json", "yaml", "shell", "http", "prose", "url"])
    plain(f"# {fake.sentence()}\n")
    for _ in range(rng.randint(2, 5)):
        name = rng.choice(["API", "CLIENT", "APP", "SERVICE", "WEBHOOK", "DB", "SESSION", "SIGNING"])
        label = rng.choice(["SECRET", "TOKEN", "KEY", "API_KEY", "AUTH_TOKEN", "PRIVATE_KEY", "PASSWORD"])
        value = short_secret(rng) if rng.random() < 0.2 else None
        if style == "env":
            plain(f"{name}_HOST={fake.domain_name()}\n")
            line(f"{name}_{label}=", value)
        elif style == "json":
            line(f'  "{name.lower()}_{label.lower()}": "', value, '",\n')
            plain(f'  "{name.lower()}_url": "https://{fake.domain_name()}/api",\n')
        elif style == "yaml":
            line(f"{name.lower()}:\n  {label.lower()}: ", value)
            plain(f"  timeout: {rng.randint(1, 60)}\n")
        elif style == "shell":
            line(f"export {name}_{label}='", value, "'\n")
        elif style == "http":
            plain(f"GET /v1/{fake.word()} HTTP/1.1\nHost: {fake.domain_name()}\n")
            line("Authorization: Bearer ", value)
        elif style == "url":
            param = rng.choice(["token", "access_token", "api_key", "key", "sig", "secret"])
            line(f"https://{fake.domain_name()}/{fake.word()}?user={fake.user_name()}&{param}=", value)
        elif rng.random() < 0.5:
            line(f"{fake.sentence()} The new key for {fake.company()} is ", value, f". {fake.sentence()}\n")
        else:
            # No label at all: a password handed over in prose.
            line(f"{fake.sentence()} Per {fake.company()} usa ", password(rng), f" da domani. {fake.sentence()}\n")
    return parts


def normal_doc(fake, rng):
    lines = []
    style = rng.choice(["code", "config", "log", "readme", "lock", "html", "invoice"])
    if style == "code":
        for _ in range(rng.randint(8, 20)):
            ident = "".join(w.capitalize() for w in fake.words(rng.randint(2, 4)))
            lines.append(rng.choice([
                f"fn {ident[0].lower() + ident[1:]}(ctx: &mut {ident}Context) -> Result<{ident}, Error> {{",
                f"    let {'_'.join(fake.words(3))} = self.{'_'.join(fake.words(2))}.get();",
                f"import {{ {ident}Provider }} from '../components/{ident}/{ident}Provider';",
                f"    // TODO({fake.user_name()}): {fake.sentence()}",
                f"const {ident.upper()}_TIMEOUT_MS = {rng.randint(100, 99999)};",
                f"    assert_eq!(result.{'_'.join(fake.words(2))}, \"{fake.word()}\");",
            ]))
    elif style == "config":
        lines += [f"[{fake.word()}]", f"path = C:\\Users\\{fake.user_name()}\\AppData\\Local\\{fake.word()}\\cache",
                  f"url = https://{fake.domain_name()}/{fake.uri_path()}?page={rng.randint(1, 9)}&sort=desc",
                  f"id = {uuid.UUID(int=rng.getrandbits(128))}",
                  f"commit = {hashlib.sha1(fake.text().encode()).hexdigest()}",
                  f"checksum: sha256:{hashlib.sha256(fake.text().encode()).hexdigest()}",
                  f"image = registry.example.com/{fake.word()}/{fake.word()}@sha256:"
                  f"{hashlib.sha256(fake.text().encode()).hexdigest()}",
                  f"version = {rng.randint(0, 9)}.{rng.randint(0, 30)}.{rng.randint(0, 99)}-beta.{rng.randint(1, 9)}",
                  f"output_dir = /var/lib/{fake.word()}/{fake.word()}_{fake.word()}/{rng.randint(2020, 2026)}"]
    elif style == "log":
        for _ in range(rng.randint(10, 25)):
            lines.append(f"{fake.iso8601()} INFO [{fake.word()}-{rng.randint(1, 9)}] "
                         f"request_id={uuid.UUID(int=rng.getrandbits(128))} {fake.http_method()} "
                         f"/{fake.uri_path()} status={rng.choice([200, 201, 404, 500])} "
                         f"took={rng.randint(1, 900)}ms user={fake.user_name()}")
    elif style == "readme":
        for _ in range(rng.randint(3, 8)):
            lines.append(fake.paragraph(nb_sentences=rng.randint(3, 6)))
            lines.append(f"See https://github.com/{fake.user_name()}/{fake.word()}-{fake.word()}/blob/main/"
                         f"docs/{fake.word()}_{fake.word()}.md for details.")
    elif style == "lock":
        for _ in range(rng.randint(5, 12)):
            name = f"{fake.word()}-{fake.word()}"
            digest = base64.b64encode(hashlib.sha512(name.encode()).digest()).decode()
            lines += [f'    "node_modules/{name}": {{', f'      "version": "{rng.randint(1, 9)}.{rng.randint(0, 20)}.0",',
                      f'      "resolved": "https://registry.npmjs.org/{name}/-/{name}-1.0.0.tgz",',
                      f'      "integrity": "sha512-{digest}"', "    },"]
    elif style == "html":
        png = base64.b64encode(bytes(rng.getrandbits(8) for _ in range(rng.randint(60, 300)))).decode()
        lines += [f'<div class="{fake.word()}-{fake.word()}__{fake.word()}--active">',
                  f'  <img alt="{fake.word()}" src="data:image/png;base64,{png}">',
                  f'  <a href="https://{fake.domain_name()}/{fake.uri_path()}">{fake.sentence()}</a>',
                  f".{fake.word()}-{fake.word()} {{ color: #{rand(rng, '0123456789abcdef', 6)}; }}", "</div>"]
    else:
        lines += [f"INVOICE INV-{rng.randint(2020, 2026)}-{rng.randint(10000, 99999)}",
                  f"Order ORD-{rand(rng, string.ascii_uppercase, 3)}-{rng.randint(100000, 999999)}",
                  f"Customer: {fake.name()}, {fake.address()}",
                  f"Tracking: {rand(rng, string.ascii_uppercase, 2)}{rng.randint(10**8, 10**9)}IT",
                  f"Product SKU {rand(rng, string.ascii_uppercase, 4)}-{rng.randint(1000, 9999)}-"
                  f"{rand(rng, string.ascii_uppercase, 2)}", fake.paragraph()]
    return "\n".join(lines) + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("out", nargs="?", default="test-data/synth-entropy")
    ap.add_argument("--secrets", type=int, default=60)
    ap.add_argument("--normal", type=int, default=200)
    ap.add_argument("--seed", type=int, default=7)
    args = ap.parse_args()
    rng = random.Random(args.seed)
    fake = Faker("it_IT")
    fake.seed_instance(args.seed)
    out = Path(args.out)
    (out / "secrets").mkdir(parents=True, exist_ok=True)
    (out / "normal").mkdir(parents=True, exist_ok=True)
    n_sec = 0
    for i in range(args.secrets):
        data, truth = bytearray(), []
        for text, kind in secret_doc(fake, rng):
            b = text.encode()
            if kind:
                truth.append({"category": "entropy", "kind": kind, "value": text,
                              "range": [len(data), len(data) + len(b)], "start": len(data), "end": len(data) + len(b)})
            data += b
        path = out / "secrets" / f"secret_{i:03d}.txt"
        path.write_bytes(bytes(data))
        Path(str(path) + ".truth.json").write_text(json.dumps(
            {"file": path.name, "kind": "text", "conditions": [], "secrets": truth}, indent=1), "utf-8")
        n_sec += len(truth)
    for i in range(args.normal):
        path = out / "normal" / f"normal_{i:03d}.txt"
        path.write_text(normal_doc(fake, rng), "utf-8")
        Path(str(path) + ".truth.json").write_text(json.dumps(
            {"file": path.name, "kind": "text", "conditions": [], "secrets": []}, indent=1), "utf-8")
    print(f"wrote {args.secrets} documents with {n_sec} random secrets and {args.normal} normal documents to {out}")


if __name__ == "__main__":
    main()
