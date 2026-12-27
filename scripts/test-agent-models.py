#!/usr/bin/env python3
"""Model selection persistence and role configuration contract."""
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "apps/agent"))
import applefit
import models
import session


class ModelTests(unittest.TestCase):
    def test_choices_are_private_and_apply_only_to_selected_roles(self):
        with tempfile.TemporaryDirectory() as temporary, patch.dict(os.environ, {"XDG_STATE_HOME": temporary}):
            self.assertEqual(models.selections(), {})
            models.activate("openai")
            with patch.object(models, "catalog", return_value=["openai/example"]):
                models.save("builder", "openai/example")
            path = models.service_path("openai")
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            profiles = Path(temporary) / "profiles"
            profiles.mkdir()
            for role in models.ROLES:
                (profiles / f"{role}.md").write_text(role)
            with patch.object(session, "ASSETS", Path(temporary)):
                config = json.loads(session.role_config())
            self.assertEqual(config["agent"]["angi-builder"]["model"], "openai/example")
            self.assertNotIn("model", config["agent"]["angi-tester"])
            with patch.object(models, "catalog", return_value=[]):
                with self.assertRaises(ValueError):
                    models.save("tester", "openai/unavailable")
            self.assertEqual(models.selections(), {"builder": "openai/example"})

    def test_unknown_roles_and_malformed_settings_are_rejected(self):
        with tempfile.TemporaryDirectory() as temporary, patch.dict(os.environ, {"XDG_STATE_HOME": temporary}):
            models.activate("openai")
            with self.assertRaises(ValueError):
                models.save("unknown", "openai/example")
            path = models.settings_path()
            path.write_text('{"tester": 42}')
            with self.assertRaises(RuntimeError):
                models.selections()

    def test_applying_chat_model_updates_every_role_only_for_the_active_provider(self):
        with tempfile.TemporaryDirectory() as temporary, patch.dict(os.environ, {"XDG_STATE_HOME": temporary}):
            models.activate("openai")
            models.atomic_write(models.service_path("openai"), {"os": "openai/chat", "tester": "openai/review"})
            models.atomic_write(models.service_path("lmstudio"), {"builder": "lmstudio/local"})
            with patch.object(models, "catalog", return_value=["openai/chat", "openai/review"]) as catalog:
                models.save_all("openai/chat")
                catalog.assert_called_once_with("openai")
                self.assertEqual(models.active_selections(), dict.fromkeys(models.ALL_ROLES, "openai/chat"))
                self.assertEqual(models.selections("lmstudio"), {"builder": "lmstudio/local"})
                with self.assertRaises(ValueError):
                    models.save_all("lmstudio/local")
                models.save("tester", "openai/review")
            self.assertEqual(models.active_selections(), {
                **dict.fromkeys(models.ALL_ROLES, "openai/chat"), "tester": "openai/review",
            })

    def test_linked_roles_follow_later_model_picks_and_keep_them_when_unlinked(self):
        with tempfile.TemporaryDirectory() as temporary, patch.dict(os.environ, {"XDG_STATE_HOME": temporary}):
            models.activate("openai")
            with patch.object(models, "catalog", return_value=["openai/first", "openai/second"]):
                models.set_follow_chat_model("openai", True)
                self.assertEqual(models.active_selections(), {})
                models.save("os", "openai/first")
                self.assertEqual(models.active_selections(), dict.fromkeys(models.ALL_ROLES, "openai/first"))
                models.save("os", "openai/second")
                self.assertEqual(models.active_selections(), dict.fromkeys(models.ALL_ROLES, "openai/second"))
                models.activate("lmstudio")
                self.assertFalse(models.follows_chat_model("lmstudio"))
                models.activate("openai")
                self.assertTrue(models.follows_chat_model("openai"))
                models.set_follow_chat_model("openai", False)
                self.assertEqual(models.active_selections(), dict.fromkeys(models.ALL_ROLES, "openai/second"))
                models.save("tester", "openai/first")
            self.assertEqual(models.active_selections(), {
                **dict.fromkeys(models.ALL_ROLES, "openai/second"), "tester": "openai/first",
            })

    def roles(self, temporary):
        profiles = Path(temporary) / "profiles"
        profiles.mkdir(exist_ok=True)
        for role in models.ROLES:
            (profiles / f"{role}.md").write_text(role)
        return patch.object(session, "ASSETS", Path(temporary))

    def test_only_one_service_is_active_and_only_its_models_apply(self):
        apple = {"npm": "x", "models": {"base": {}}}
        with tempfile.TemporaryDirectory() as temporary, patch.dict(os.environ, {"XDG_STATE_HOME": temporary, "XDG_CONFIG_HOME": temporary}):
            self.assertIsNone(models.active())
            with patch.object(models, "catalog", return_value=["openai/example"]):
                with self.assertRaises(ValueError):  # nothing is active yet
                    models.save("builder", "openai/example")
            models.activate("openai")
            with patch.object(models, "catalog", side_effect=lambda provider: [provider + "/example"]):
                models.save("builder", "openai/example")
                with self.assertRaises(ValueError):  # another service's model
                    models.save("tester", "apple/example")
            with patch("providers.apple_config", return_value=apple), self.roles(temporary):
                config = json.loads(session.role_config())
                self.assertEqual(config["agent"]["angi-builder"]["model"], "openai/example")
                self.assertNotIn("provider", config)  # Apple's server is not offered while OpenAI is active
                models.activate("apple")
                config = json.loads(session.role_config())
                # OpenAI's choice is kept but not used: the builder runs on an Apple model, not on OpenCode's last-used default.
                self.assertEqual(config["agent"]["angi-builder"]["model"], "apple/base")
                # Apple's server is reached through the local size guard, with its own models unchanged.
                self.assertEqual(config["provider"]["apple"]["models"], apple["models"])
                self.assertEqual(config["provider"]["apple"]["options"]["baseURL"], applefit.URL)
            self.assertEqual(models.selections(), {"builder": "openai/example"})
            models.activate("openai")
            with self.roles(temporary):
                self.assertEqual(json.loads(session.role_config())["agent"]["angi-builder"]["model"], "openai/example")

    def test_existing_choices_decide_the_service_until_one_is_chosen(self):
        with tempfile.TemporaryDirectory() as temporary, patch.dict(os.environ, {"XDG_STATE_HOME": temporary}):
            models.atomic_write(models.settings_path(), {"orchestrator": "openai/gpt"})
            self.assertEqual(models.active(), "openai")
            models.activate("apple")
            self.assertEqual(models.active(), "apple")
            self.assertEqual(models.active_selections(), {})

    def test_changing_the_same_role_on_another_service_preserves_legacy_and_new_choices(self):
        with tempfile.TemporaryDirectory() as temporary, patch.dict(os.environ, {"XDG_STATE_HOME": temporary}):
            models.atomic_write(models.settings_path(), {"builder": "openai/old", "tester": "openai/review"})
            with patch.object(models, "catalog", side_effect=lambda provider: [f"{provider}/new"]):
                models.activate("lmstudio")
                models.save("builder", "lmstudio/new")
                models.activate("openai")
                self.assertEqual(models.selections()["builder"], "openai/old")
                models.save("builder", "openai/new")
            self.assertEqual(models.active_selections(), {"builder": "openai/new", "tester": "openai/review"})
            self.assertEqual(models.selections("lmstudio"), {"builder": "lmstudio/new"})
            self.assertEqual(json.loads(models.settings_path().read_text())["builder"], "openai/old")

    def test_unknown_service_and_damaged_service_choice_are_rejected(self):
        with tempfile.TemporaryDirectory() as temporary, patch.dict(os.environ, {"XDG_STATE_HOME": temporary}):
            with self.assertRaises(ValueError):
                models.activate("claude")
            models.active_path().parent.mkdir()
            models.active_path().write_text("not json")
            with self.assertRaises(RuntimeError):
                models.active()


if __name__ == "__main__":
    unittest.main()
