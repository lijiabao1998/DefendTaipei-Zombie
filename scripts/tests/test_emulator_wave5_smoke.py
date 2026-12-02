"""Acceptance helpers only; fixtures never masquerade as emulator captures."""
import copy
import importlib.util
import json
from pathlib import Path
import sys
import unittest
from unittest import mock

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
SPEC = importlib.util.spec_from_file_location('emulator_wave5_smoke', SCRIPTS / 'emulator-wave5-smoke.py')
smoke = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(smoke)


def baseline():
    return {'version': 2, 'world_id': 'wanhua-outbreak-v1', 'world_revision': 1, 'player': {'position': [0, 0, 0], 'hp': 19, 'bleed': True, 'stun': 4},
            'campaign': {'speed': 20, 'sleeping': True, 'notice_t': 7, 'day_hours': 4},
            'needs': {'hunger': 10, 'thirst': 20, 'fatigue': 60},
            'world': {'dead': [9, 72], 'loot': [['test', [['water', 3]]]]},
            'map': {'notes': ['unrelated original annotation']}, 'role_id': 'office',
            'inventory': {'items': [['rice', 1]], 'equipped': ''}, 'vehicles': {'old': True}}


class Wave5AcceptanceTests(unittest.TestCase):
    def test_every_fixture_install_refuses_non_emulator_before_writing(self):
        with mock.patch.object(smoke.audio, 'adb', return_value='0') as adb, \
             mock.patch.object(smoke.subprocess, 'run') as run:
            with self.assertRaisesRegex(RuntimeError, 'disposable Android emulator'):
                smoke.install_exact(b'not sent', Path('/unused'), 'test')
            adb.assert_called_once_with('shell', 'getprop', 'ro.kernel.qemu')
            run.assert_not_called()

    def test_preparation_preserves_unrelated_campaign_and_keeps_input_immutable(self):
        descriptor = json.loads(smoke.FIXTURE.read_text())
        original = baseline()
        before = copy.deepcopy(original)
        descriptor_before = copy.deepcopy(descriptor)
        prepared = smoke.prepare_scenario(original, descriptor, 'civilian')
        self.assertEqual(original, before)
        self.assertEqual(descriptor, descriptor_before)
        self.assertEqual(prepared['map'], original['map'])
        self.assertEqual(prepared['world']['loot'], original['world']['loot'])
        self.assertEqual(prepared['role_id'], original['role_id'])
        self.assertEqual(prepared['campaign']['day_hours'], 4)
        self.assertIn(72, prepared['world']['dead'])
        self.assertTrue(set(range(64)) <= set(prepared['world']['dead']))
        car = smoke.vehicle(prepared, descriptor['civilian']['vehicle_id'])
        self.assertEqual((car['fuel'], car['tyre'], car['battery']), (4, .3, .2))
        self.assertIsNone(prepared['vehicles']['current'])
        self.assertEqual(smoke.bag(prepared), {'gas': 2, 'patch': 1, 'carbat': 1, 'hose': 1})
        self.assertEqual(prepared['armor'], descriptor['civilian']['armor'])

    def test_old_or_wrong_world_fixtures_are_refused_before_private_slot_writes(self):
        for identity in ({'version': 1},
                         {'version': 2, 'world_id': 'other', 'world_revision': 1},
                         {'version': 2, 'world_id': 'wanhua-outbreak-v1', 'world_revision': 2},
                         {'version': 2, 'world_id': 'wanhua-outbreak-v1', 'world_revision': True}):
            with self.subTest(identity=identity), \
                    mock.patch.object(smoke.audio, 'adb', return_value='1') as adb, \
                    mock.patch.object(smoke.subprocess, 'run') as run:
                with self.assertRaises(AssertionError):
                    smoke.install_exact(json.dumps(identity).encode(), Path('/unused'), 'invalid')
                adb.assert_called_once_with('shell', 'getprop', 'ro.kernel.qemu')
                run.assert_not_called()

    def test_armored_fixture_keeps_live_target_and_real_mounted_ammunition(self):
        descriptor = json.loads(smoke.FIXTURE.read_text())
        prepared = smoke.prepare_scenario(baseline(), descriptor, 'armored')
        self.assertEqual(smoke.ammo_total(smoke.vehicle(prepared, 50000)), [38, 1650])
        self.assertEqual(len(prepared['armor']['units']), 1)
        self.assertFalse(prepared['armor']['units'][0]['destroyed'])
        self.assertFalse(prepared['armor']['units'][0]['abandoned'])
        self.assertEqual(smoke.bag(prepared), {})
        self.assertEqual(prepared['player']['hp'], 100)
        self.assertFalse(prepared['player']['bleed'])

    def test_duplicate_or_missing_authoritative_ids_fail(self):
        for fleet in [[], [{'id': 3}, {'id': 3}]]:
            with self.subTest(fleet=fleet), self.assertRaises(AssertionError):
                smoke.vehicle({'vehicles': {'vehicles': fleet}}, 3)

    def test_invalid_inventory_or_ammunition_cannot_pass_conservation_checks(self):
        for entries in [[['gas', 1], ['gas', 1]], [['gas', -1]], [['gas', True]], [['gas', 1.5]]]:
            with self.subTest(entries=entries), self.assertRaises(AssertionError):
                smoke.bag({'inventory': {'items': entries}})
        for ready in [-1, True, .5]:
            with self.subTest(ready=ready), self.assertRaises(AssertionError):
                smoke.ammo_total({'gun': {'selected': 0, 'guns': [{'ready': ready, 'reserve': 1}]}})

    def test_touch_targets_are_real_nonempty_minmax_rectangles(self):
        self.assertEqual(smoke.center([10, 20, 30, 40]), (20, 30))
        for rect in [[10, 20, 0, 0], [1, 2, 1, 4], [1, 2, 3]]:
            with self.subTest(rect=rect), self.assertRaises(AssertionError):
                smoke.center(rect)

    def test_reload_wait_follows_measured_frame_interval(self):
        # Fast frames: game time keeps up with wall time, so the former floor applies.
        self.assertEqual(smoke.reload_wait_seconds(22.0, 16.7), 180.0)
        self.assertEqual(smoke.reload_wait_seconds(22.0, 0.0), 180.0)
        # DefendTaipei-Android runs 46534970035 (green, 1.8 s/frame) and 46715938232 (red at a fixed 180 s, 2.09 s/frame).
        self.assertAlmostEqual(smoke.reload_wait_seconds(22.0, 1800.0), 1.5 * 22.0 / 0.25 * 1.8)
        self.assertAlmostEqual(smoke.reload_wait_seconds(22.0, 2090.0), 1.5 * 22.0 / 0.25 * 2.09)
        self.assertGreater(smoke.reload_wait_seconds(22.0, 2090.0), 22.0 / 0.25 * 2.09)
        # A stalled emulator cannot hold the script past its own CI timeout.
        self.assertEqual(smoke.reload_wait_seconds(22.0, 10000.0), smoke.RELOAD_WAIT_CAP_SECONDS)

    def test_latest_frame_interval_ignores_paused_and_empty_samples(self):
        line = ('DTPERF fps={fps} avg_ms={ms} p99_ms=1.00 max_ms=1.00 entities=4807 overlay=1 '
                'target=30 scale=70 paused={paused} measurement=app_frame_interval')
        text = '\n'.join([line.format(fps=0.5, ms='2141.95', paused=0),
                          line.format(fps=0.5, ms='2086.21', paused=0),
                          line.format(fps=0.4, ms='2500.00', paused=1),
                          line.format(fps=0.0, ms='0.00', paused=0)])
        self.assertEqual(smoke.latest_frame_ms(text), 2086.21)
        self.assertEqual(smoke.latest_frame_ms('no samples'), 0.0)


if __name__ == '__main__':
    unittest.main()
