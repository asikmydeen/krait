#!/usr/bin/env python3
"""Check a Saanru emitted-C guard inventory, its expressions and the arithmetic of its evidence."""
import hashlib
import json
import re
import sys
from pathlib import Path

from check_evidence import Wrong, check_file

# Only real C tokens count. Literal contents, braces in comments and quoted guest source
# never introduce a guard or close the parentheses around an annotated expression.
TOKENS = re.compile(r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])*\'|//[^\n]*|/\*.*?\*/', re.S)
ID = r"(?:bounds|arithmetic)-[0-9a-f]{16}"
HASH = r"[0-9a-f]{64}"
MARK = re.compile(rf"/\* saanru elided ({ID}) ({HASH}) \*/")
ROW = re.compile(rf"({ID}) ({HASH}) ([1-9][0-9]*)")
INVENTORY = "/* saanru lowering inventory v1\n"


def structure(source):
    clean = list(source)
    notes = []
    counts = None
    inventory_at = 0
    byte_at = 0
    previous = 0
    for token in TOKENS.finditer(source):
        start, end = token.span()
        byte_at += len(source[previous:start].encode("utf-8"))
        previous = start
        comment = token.group()
        clean[start:end] = " " * (end - start)
        if comment.startswith("/* saanru elided "):
            match = MARK.fullmatch(comment)
            if not match:
                raise Wrong("malformed generated guard identity")
            notes.append((start, end, *match.groups(), byte_at))
        elif comment.startswith("/* saanru lowering inventory"):
            if counts is not None or not comment.startswith(INVENTORY):
                raise Wrong("ambiguous lowering inventory")
            counts = set()
            inventory_at = byte_at
            for row in comment[len(INVENTORY):-2].splitlines():
                match = ROW.fullmatch(row)
                if not match:
                    raise Wrong("malformed lowering inventory")
                identity, digest, at = match.groups()
                # Counted back from the inventory: a build can put lines at the top afterwards.
                key = identity, digest, inventory_at - int(at)
                if key in counts:
                    raise Wrong("duplicate lowering inventory row")
                counts.add(key)
    return "".join(clean), notes, counts


def markers(source):
    _, notes, _ = structure(source)
    return (identity for _, _, identity, _, _ in notes)


def closing_paren(clean, start):
    # Runtime text can contain preprocessor alternatives with unbalanced delimiters.
    # Only pair the ordinary parentheses enclosing a guard in generated function code.
    if start < 0 or clean[start] != "(":
        raise Wrong("guard annotation is outside its expression")
    depth = 1
    for i in range(start + 1, len(clean)):
        if clean[i] == "(":
            depth += 1
        elif clean[i] == ")":
            depth -= 1
            if depth == 0:
                return i
    raise Wrong("unterminated annotated expression")


def same_operation(op, code, prefix):
    if not code.strip():
        return False
    # Polymorphic buffer operations carry their element type in the C helper name.
    if op == "index":
        return re.search(r"\.data\[\(int64_t\)\(", code) and code.endswith("]")
    if op in ("buffer_get", "buffer_set"):
        helper = "read" if op == "buffer_get" else "write"
        return re.match(rf"saanru_buf_{helper}_[a-zA-Z0-9_]+\(", code)
    if op == "str_byte":
        return code.startswith("saanru_str_read(")
    if op == "buffer_filled":
        return re.search(r"saanru_buf_filled_\w+\($", prefix)
    if op == "shift":
        return code.startswith("(int64_t)(") and re.search(r"(?:<<|>>)\s*$", prefix)
    if op == "fit":
        # Eliding the narrowing guard returns the operand itself. It can be any C expression.
        return True
    operator = {"add":"+", "sub":"-", "mul":"*", "div":"/", "rem":"%"}.get(op)
    if operator is None or not re.match(r"^\(\((?:u?int64_t)\)\(", code):
        return False
    # A worker casts the sum or product of two unsigned partial values back to i64.
    cast = "((int64_t)((uint64_t)"
    if op in ("add", "mul") and code.startswith(cast + "("):
        left_end = closing_paren(code, len(cast))
        right_cast = f" {operator} (uint64_t)"
        if code.startswith(right_cast + "(", left_end + 1):
            right_end = closing_paren(code, left_end + 1 + len(right_cast))
            if code[right_end + 1:] == "))":
                return True
    depth = 0
    for i, c in enumerate(code):
        if c == "(": depth += 1
        elif c == ")": depth -= 1
        elif depth == 1 and c == operator and re.match(r"\s*\((?:u?int64_t)\)\(", code[i+1:]):
            return True
    return False


def verify(c_path, evidence):
    check_file(evidence)
    claims = {}
    for function in json.loads(Path(evidence).read_text())["functions"]:
        occurrences = {}
        for claim in function["obligations"]:
            identity_key = "\n".join([function["function"], claim["kind"], claim.get("callee", ""), claim["text"]])
            n = occurrences.get(identity_key, 0)
            occurrences[identity_key] = n + 1
            # The version-one evidence format uses FNV-1a over the name, kind, source and ordinal.
            value = 0xcbf29ce484222325
            for byte in f"{identity_key}\n{n}".encode("utf-8"):
                value = ((value ^ byte) * 0x100000001b3) & 0xffffffffffffffff
            if claim["id"] != f"{claim['kind']}-{value:016x}":
                raise Wrong("obligation ID disagrees with its source identity")
            if claim["kind"] not in {"bounds", "arithmetic"}:
                continue
            identity = claim["id"]
            if identity in claims or not identity.startswith(claim["kind"] + "-"):
                raise Wrong(f"ambiguous or inconsistent guard identity {identity}")
            claims[identity] = claim
    source = Path(c_path).read_bytes().decode("utf-8")
    clean, notes, expected = structure(source)
    if expected is None:
        raise Wrong("expected a lowering inventory from a checked --emit-c build")
    observed = {(identity, digest, at) for _, _, identity, digest, at in notes}
    if observed != expected:
        raise Wrong("missing, extra or changed guard site in the lowering inventory")
    previous_end = None
    for start, end, identity, digest, _ in notes:
        claim = claims.get(identity)
        if not claim or claim["status"] != "proved":
            raise Wrong(f"generated C uses {identity} without a proved certificate")
        if source[end:end + 1] != " ":
            raise Wrong(f"lowered expression differs at {identity}")
        # An outer annotation reuses the parentheses of an already annotated operand.
        # Consecutive markers then have one opening and closing pair, but distinct digests.
        if previous_end is None or start != previous_end + 1:
            opening = start - 1
            stop = closing_paren(clean, opening)
        previous_end = end
        # The annotation has parentheses of its own, or is inside of those that the expression has.
        for before, after in ("", ""), ("(", ")"):
            if not before and source.startswith("/* saanru elided ", end + 1):
                continue  # An annotated operand already had parentheses when it was hashed.
            code = before + source[end + 1:stop] + after
            if hashlib.sha256(code.encode()).hexdigest() == digest:
                break
        else:
            raise Wrong(f"lowered expression differs at {identity}")
        if not same_operation(claim.get("operation"), before + clean[end + 1:stop] + after, clean[max(0, opening - 511):opening]):
            raise Wrong(f"lowered operation disagrees with evidence at {identity}")
    return len(notes)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("usage: check_lowering.py generated.c evidence.json")
    try:
        print(f"{verify(*sys.argv[1:])} guard annotations matched proved evidence and lowered operations")
    except (Wrong, KeyError, TypeError, ValueError, OSError) as e:
        sys.exit(str(e))
