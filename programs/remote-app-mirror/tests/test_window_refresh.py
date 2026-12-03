import importlib.util
import unittest
from pathlib import Path
from unittest.mock import patch


MODULE_PATH = Path(__file__).parents[1] / "mirror.py"
SPEC = importlib.util.spec_from_file_location("mirror", MODULE_PATH)
mirror = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(mirror)


class WindowRefreshTests(unittest.TestCase):
    def setUp(self):
        handler = mirror.MirrorHandler
        handler.window = {
            "id": 1,
            "owner": "ExampleApp",
            "title": "Example App · ui-acceptance",
            "x": 0,
            "y": 0,
            "width": 1280,
            "height": 860,
        }
        handler.window_owner = "ExampleApp"
        handler.window_title = "Example App · ui-acceptance"
        handler.window_selector = "example app · ui-acceptance"
        handler.last_window_check = -1

    def test_refresh_picks_up_resized_recreated_window(self):
        expanded_window = {
            "id": 2,
            "owner": "ExampleApp",
            "title": "Example App · ui-acceptance",
            "x": 40,
            "y": 20,
            "width": 1920,
            "height": 1080,
        }
        with patch.object(mirror, "run_window_list", return_value=[expanded_window]):
            current = mirror.MirrorHandler.current_window()

        self.assertEqual(current, expanded_window)

    def test_missing_window_is_not_reported_as_current(self):
        with patch.object(mirror, "run_window_list", return_value=[]):
            current = mirror.MirrorHandler.current_window()

        self.assertIsNone(current)


if __name__ == "__main__":
    unittest.main()
