#!/usr/bin/env python3
"""文件职责：验证 MTR01 UI 路径、哈希、语义和唯一配置来源构建门禁，不启动 Cargo。"""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

REPO = Path(__file__).resolve().parent.parent
BUILDER = REPO / "scripts/build-plugin.sh"


def write_json(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n")


def change_json(path, change):
    value = json.loads(path.read_text())
    change(value)
    write_json(path, value)


def refresh_hash(bundle, name, key):
    resources = bundle / "Contents/Resources"
    digest = hashlib.sha256((resources / name).read_bytes()).hexdigest()
    change_json(resources / "plugin.json", lambda manifest: manifest["files"].update({key: digest}))


with tempfile.TemporaryDirectory(prefix="mtr01-ui-guard-") as temporary:
    root = Path(temporary)
    binary = root / "bin"
    binary.mkdir()
    fake_cargo = binary / "cargo"
    metadata = {
        "target_directory": str(root / "target"),
        "packages": [{
            "name": "leeway-protocol-mtr01-plugin",
            "targets": [{"name": "leeway_mtr01_plugin", "kind": ["cdylib"]}],
        }],
    }
    fake_cargo.write_text(
        "#!/usr/bin/env python3\nimport json, sys\n"
        "assert sys.argv[1] == 'metadata', 'This test must not build.'\n"
        + "print(" + repr(json.dumps(metadata)) + ")\n"
    )
    fake_cargo.chmod(0o755)
    environment = dict(os.environ, PATH=str(binary) + os.pathsep + os.environ["PATH"])
    environment.pop("LEEWAY_PLUGIN_BUNDLE_OUTPUT", None)
    cases = [
        "baseline", "changed_hash", "missing_ui", "missing_hash", "outside_path",
        "synthetic_action", "weak_key_pattern", "symlink_ui", "legacy_field", "missing_required_key",
    ]
    for case in cases:
        bundle = root / case
        shutil.copytree(REPO / "bundle", bundle)
        resources = bundle / "Contents/Resources"
        ui = resources / "ui.json"
        manifest = resources / "plugin.json"
        if case == "changed_hash":
            ui.write_text(ui.read_text() + "\n")
        elif case == "missing_ui":
            ui.unlink()
        elif case == "missing_hash":
            change_json(manifest, lambda value: value["files"].pop("uiSha256"))
        elif case == "outside_path":
            change_json(manifest, lambda value: value.update(uiFile="../outside.json"))
        elif case == "synthetic_action":
            change_json(ui, lambda value: value.update(
                controlLayout={"type": "flow", "controls": [{"actionId": "configureBms"}]}
            ))
            refresh_hash(bundle, "ui.json", "uiSha256")
        elif case == "weak_key_pattern":
            change_json(ui, lambda value: value["configForm"]["dataSchema"]["properties"]["cmacKey"].update(pattern=".*"))
            refresh_hash(bundle, "ui.json", "uiSha256")
        elif case == "symlink_ui":
            ui.unlink()
            ui.symlink_to(REPO / "bundle/Contents/Resources/ui.json")
        elif case == "legacy_field":
            change_json(resources / "configuration.json", lambda value: value["fields"].append({
                "id": "cmacKey", "type": "secretBytes", "encoding": "hex", "length": 16, "required": False,
            }))
            refresh_hash(bundle, "configuration.json", "configurationSha256")
        elif case == "missing_required_key":
            change_json(ui, lambda value: value["configForm"]["dataSchema"].pop("required"))
            refresh_hash(bundle, "ui.json", "uiSha256")
        completed = subprocess.run(
            ["bash", str(BUILDER), "--validate-template", "--json"],
            env=dict(environment, LEEWAY_PLUGIN_BUNDLE_SOURCE=str(bundle)),
            text=True, capture_output=True, check=False,
        )
        result = json.loads(completed.stdout)
        if case == "baseline":
            assert completed.returncode == 0 and result["ok"] is True, (case, result)
        else:
            assert completed.returncode == 4, (case, completed.returncode, result)
            assert result["ok"] is False and result["error"]["code"] == "template_invalid", (case, result)
        print(f"PASS {case}")
    print(f"{len(cases)} UI build guard cases passed; real Cargo was not invoked.")
