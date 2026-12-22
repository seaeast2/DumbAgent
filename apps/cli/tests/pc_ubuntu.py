"""Run with python3 -B apps/cli/tests/pc_ubuntu.py on Ubuntu."""
import importlib.util
import os
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

spec = importlib.util.spec_from_file_location("pc", Path(__file__).parents[1] / "src/pc.py")
pc = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pc)


class DesktopTest(unittest.TestCase):
    def setUp(self):
        self.desktop = Mock()
        self.desktop.frame.return_value.size = (800, 500)
        self.target = ("SEARCH", 50, 70)
        self.items = [self.target]
        self.backend = Mock(return_value=self.desktop)
        for mock in (patch.dict(os.environ, WAYLAND_DISPLAY="test"),
                     patch.object(pc, "Portal", self.backend),
                     patch.object(pc.time, "sleep"), patch.object(pc.sys.stdin, "isatty", return_value=True),
                     patch.object(pc, "plan", return_value="1")):
            mock.start()
            self.addCleanup(mock.stop)

    def run_edit(self, approve="yes", goal="SEARCH 클릭", items=None, second=None):
        with patch("builtins.input", return_value=approve), patch.object(
                pc, "words", side_effect=[items or self.items, second or self.items]):
            pc.main("dumbagent", "edit", "hello", goal)

    def test_read_never_requests_input(self):
        with patch.object(pc, "words", return_value=self.items):
            pc.main("dumbagent", "read", "", "읽어줘")
        self.backend.assert_called_once_with(False)
        self.desktop.click.assert_not_called()

    def test_approved_single_click(self):
        self.run_edit()
        self.desktop.click.assert_called_once_with(50, 70, "hello")
        self.desktop.close.assert_called_once()

    def test_reject(self):
        for case in [dict(approve="no"), dict(goal="다른 버튼"),
                     dict(items=self.items*2), dict(second=[("SEARCH", 51, 70)])]:
            with self.subTest(case=case), self.assertRaises(ValueError):
                self.run_edit(**case)
            self.desktop.click.assert_not_called()
        self.assertEqual(self.desktop.close.call_count, 4)

    def test_no_control_characters_or_unattended_input(self):
        with self.assertRaises(ValueError):
            pc.main("dumbagent", "edit", "go\n", "SEARCH")
        with patch.object(pc.sys.stdin, "isatty", return_value=False), self.assertRaises(ValueError):
            pc.main("dumbagent", "edit", "go", "SEARCH")
        self.backend.assert_not_called()


if __name__ == "__main__":
    unittest.main()
