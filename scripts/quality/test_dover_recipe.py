"""Contract tests. No network, shared store, model, or GPU needed."""

import json
import tempfile
import unittest
from pathlib import Path
from urllib.parse import urlsplit

from verify_dover_recipe import ROOT, stage, verified


def load(path):
    return json.loads((ROOT / path).read_bytes())


class Contract(unittest.TestCase):
    def setUp(self):
        self.lock = load("app/dover-runtime.json")
        self.cpu = self.lock["profiles"]["dover-technical-cpu"]

    def test_independent_only(self):
        (model,) = [
            m for m in load("app/quality-models.json")["models"] if m["id"] == self.lock["modelId"]
        ]
        self.assertEqual(load(model["externalRecipe"]), self.lock)
        self.assertEqual(model["version"], self.lock["modelVersion"])
        self.assertEqual(model["resultProtocol"], self.lock["protocol"])
        self.assertEqual(model["artifact"], self.lock["weight"])
        self.assertEqual(model["externalRuntimeOptions"], list(self.lock["profiles"]))
        self.assertIsNone(model["export"])
        self.assertFalse(self.lock["managerRedistribution"])
        self.assertTrue(self.lock["nonCommercialOnly"])
        self.assertIn("--noncommercial", self.lock["argv"])
        self.assertFalse(
            set(self.lock["profiles"]) & {r["runtimeId"] for r in load("app/runtime-deps.json")}
        )
        for resource in self.lock["resources"]:
            verified(ROOT / resource["sourcePath"], resource)

    def test_locks(self):
        hosts = {
            "www.python.org",
            "raw.githubusercontent.com",
            "files.pythonhosted.org",
            "download-r2.pytorch.org",
            "huggingface.co",
        }
        for profile in self.lock["profiles"].values():
            wheels = self.lock["commonWheels"] + profile["wheels"]
            self.assertEqual(len(wheels), 26)
            self.assertEqual(len({w["id"] for w in wheels}), len(wheels))
            for gpu_wheel in profile["wheels"]:
                self.assertEqual("+cu128" in gpu_wheel["version"], profile["device"] == "cuda")
            files = [self.lock["python"], self.lock["weight"], *self.lock["tool"], *wheels]
            for f in files:
                uri = urlsplit(f["url"])
                self.assertEqual(uri.scheme, "https")
                self.assertIn(uri.hostname, hosts)
                self.assertFalse(uri.query)
                self.assertEqual(Path(f["filename"]).name, f["filename"])
                self.assertRegex(f["sha256"], r"^[0-9a-f]{64}$")
                self.assertGreater(f["bytes"], 0)

    def test_corrupt_cache_does_not_stage(self):
        with tempfile.TemporaryDirectory() as temp:
            cache = Path(temp)
            payload = cache / "candidate"
            archive = cache / self.lock["python"]["filename"]
            for bad in [b"short", bytes(self.lock["python"]["bytes"])]:
                archive.write_bytes(bad)
                with self.assertRaises(ValueError):
                    stage(self.lock, self.cpu, cache, payload, cache / "missing")
                self.assertFalse(payload.exists())


if __name__ == "__main__":
    unittest.main()
