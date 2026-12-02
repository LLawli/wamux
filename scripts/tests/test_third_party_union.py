"""#260: THIRD-PARTY-LICENSES.md lists every crate the musl binary or either
macOS binary links, because the tarball, the image and the PKG ship one file.

Since sqlx 0.9.1, whoami brings objc2 crates on Apple targets only, so a file
generated from the musl graph alone left them out of the PKG's notices.

Run: python3 -m unittest discover -s scripts/tests -v
Needs cargo and the dependency sources; no database.
"""
import importlib.util
import re
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
GENERATOR = REPO / "scripts" / "gen-third-party.py"
APPLE_TARGETS = ("aarch64-apple-darwin", "x86_64-apple-darwin")
# The Termux tarballs and debs ship the same file (#293); armv7 links crates
# (figment's `atomic`, and `bytemuck` through it) that no 64-bit graph does.
ANDROID_TARGETS = ("aarch64-linux-android", "armv7-linux-androideabi")
EXPECTED_TARGETS = ("x86_64-unknown-linux-musl", *APPLE_TARGETS, *ANDROID_TARGETS)


def load_generator():
    spec = importlib.util.spec_from_file_location("gen_third_party_union", GENERATOR)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def table_pairs(text):
    """(name, version) of each row of the crates table, read from the text."""
    section = text.split("## Crates", 1)[-1].split("## License texts", 1)[0]
    pairs = set()
    for line in section.splitlines():
        match = re.match(r"^\| ([^-|][^|]*) \| ([^|]+) \| ", line)
        if match and match.group(1) != "crate":
            pairs.add((match.group(1).strip(), match.group(2).strip()))
    return pairs


def package(name, version):
    return {"id": f"{name} {version}", "name": name, "version": version}


def meta_with(*deps):
    """A cargo-metadata graph: the `wamux` root depends on each of `deps`."""
    root = {"id": "wamux 0.0.0", "name": "wamux", "version": "0.0.0"}
    nodes = [{"id": root["id"], "deps": [
        {"pkg": d["id"], "dep_kinds": [{"kind": None}]} for d in deps]}]
    nodes += [{"id": d["id"], "deps": []} for d in deps]
    return {"packages": [root, *deps], "workspace_members": [root["id"]],
            "resolve": {"nodes": nodes, "root": None}}


class Union(unittest.TestCase):
    def setUp(self):
        self.gen = load_generator()

    def test_union_dedups_by_id_and_sorts(self):
        shared, musl_only, apple_only = package("tokio", "1.0.0"), package("mimalloc", "0.1.0"), \
            package("objc2", "0.3.2")
        found = self.gen.union_shipped([meta_with(shared, musl_only), meta_with(apple_only, shared)])
        self.assertEqual([(p["name"], p["version"]) for p in found],
                         [("mimalloc", "0.1.0"), ("objc2", "0.3.2"), ("tokio", "1.0.0")])

    def test_union_keeps_a_root_missing_failure(self):
        empty = {"packages": [], "workspace_members": [], "resolve": {"nodes": [], "root": None}}
        with self.assertRaises(SystemExit):
            self.gen.union_shipped([meta_with(package("tokio", "1.0.0")), empty])


class GeneratedUnion(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.gen = load_generator()
        cls.tmp = tempfile.TemporaryDirectory()
        out = Path(cls.tmp.name) / "tpl.md"
        code = cls.gen.main(["--output", str(out)])
        assert code == 0, f"generator exited {code}"
        cls.text = out.read_text()

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def test_every_apple_crate_is_a_row(self):
        rows = table_pairs(self.text)
        self.assertGreaterEqual(len(rows), 300, "absolute floor, not a derived count")
        for target in APPLE_TARGETS:
            missing = sorted(self.gen.shipped_pairs(target) - rows)
            self.assertEqual(missing, [], f"{target} links crates the file does not list")

    def test_every_android_crate_is_a_row(self):
        rows = table_pairs(self.text)
        self.assertGreaterEqual(len(rows), 300, "absolute floor, not a derived count")
        for target in ANDROID_TARGETS:
            missing = sorted(self.gen.shipped_pairs(target) - rows)
            self.assertEqual(missing, [], f"{target} links crates the file does not list")

    def test_header_names_every_target(self):
        header = self.text.split("## Crates", 1)[0]
        for target in EXPECTED_TARGETS:
            self.assertIn(f"`{target}`", header)


if __name__ == "__main__":
    unittest.main()
