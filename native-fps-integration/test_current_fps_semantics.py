"""Run the generated game functions against isolated CPython 3.14 mocks."""

import dis
import itertools
import json
from pathlib import Path
import sys
import types

from compile_fragments import SOURCES
from neox_opcodes import translate
from test_native_mocks import NS, bind, function_nodes
from test_v04_semantics import scope_with_readonly_table


def verify(generated):
    original_panel = function_nodes(generated / 'panel.original.raw')
    original_manager = function_nodes(generated / 'manager.original.raw')
    panel = function_nodes(generated / 'panel.v04.raw')
    manager = function_nodes(generated / 'manager.v04.raw')
    rates = (25, 30, 60, 90, 120, 40, 50, 240, 180, 300, 360)
    native = ('180帧', '240帧', '300帧', '360帧')
    value_order = (8, 7, 9, 10)

    # Extract the initializer emitted in the package. Run it independently of
    # the rest of the game's engine initialization.
    startup = manager['SettingManager.init_preset_render_qualities'].fields
    args, fragment = SOURCES['initialize_mapping_v04']
    source = 'def fragment(' + ','.join(args) + '):\n'
    source += ''.join('    ' + line + '\n' for line in fragment.strip().splitlines())
    source += '    __native240_continue__()\n'
    namespace = {}
    exec(compile(source, 'initializer-test', 'exec'), namespace)
    end = next(i.offset for i in dis.get_instructions(namespace['fragment'])
               if i.opname == 'LOAD_GLOBAL' and i.argval == '__native240_continue__')
    constants = startup['consts'].value
    locals_ = startup['localsplusnames'].value
    stub = (lambda self: None).__code__.replace(
        co_nlocals=len(locals_), co_varnames=locals_, co_consts=constants,
        co_stacksize=startup['stacksize'], co_flags=startup['flags'] & 0x00ffffff,
        co_names=startup['names'].value, co_linetable=b'', co_exceptiontable=b'',
        co_code=translate(startup['code'].value[:end] + bytes((0x44, constants.index(None), 0x12, 0))),
    )

    def initialize(scope, owner):
        types.FunctionType(stub, scope)(owner)

    engine_names = ['SettingManager.get_default_frame', 'SettingManager.get_normal_frame_rate_index',
                    'SettingManager.is_in_casual_frame_scene', 'SettingManager.get_casual_frame_setting',
                    'SettingManager.adjust_fps_and_apply_frame_prediction', 'SettingManager.set_frame_rate']
    ui_names = ['PanelSetting.get_frame_conf', 'PanelSetting._is_frame_locked',
                'PanelSetting.get_frame_item_data_new', 'PanelSetting.on_setting_frame_clicked_new']
    engine_cases = 0
    for frame, cache, manager_available in itertools.product(range(len(rates)), (True, False), (True, False)):
        scope, owner, _, _, _ = scope_with_readonly_table(frame=frame, cache=cache, manager=manager_available)
        bind(manager, scope, owner, engine_names)
        assert owner.get_default_frame() == rates[frame]
        if frame < 7:
            stock_scope, stock, _, _, _ = scope_with_readonly_table(frame=frame, cache=cache, manager=manager_available)
            bind(original_manager, stock_scope, stock, engine_names)
            assert stock.get_default_frame() == owner.get_default_frame()
            assert stock.adjust_fps_and_apply_frame_prediction(rates[frame]) == rates[frame]
            assert stock.prediction_calls == [False]
        fps = owner.adjust_fps_and_apply_frame_prediction(owner.get_default_frame())
        owner.set_frame_rate(fps)
        assert owner.prediction_calls == [False] and owner.setting_frame_rate == rates[frame]
        requests = scope['G'].frame_execute_mgr.requests if manager_available else scope['game3d'].requests
        assert requests == ([('user_setting', fps)] if manager_available else [fps])
        engine_cases += 1

    ui_cases = 0
    for language, extra, mumu in itertools.product(('zh', 'fr'), (False, True), (False, True)):
        scope, owner, ui, table, rows = scope_with_readonly_table(extra=extra)
        sys.modules['com.lang.Translator'].get_language = lambda: language
        scope['PatchUtils'].is_mumu = lambda: mumu
        bind(original_panel, scope, ui, ui_names)
        baseline = ui.get_frame_conf()
        initialize(scope, owner)
        assert all(scope['FRAME_RATE_DATA'].data[index] is row for index, row in rows.items())
        assert tuple(scope['FRAME_RATE_DATA'].data[i]['frame'] for i in range(1, 12)) == rates
        assert len(table) == 7
        bind(panel, scope, ui, ui_names)
        bind(manager, scope, owner, engine_names)
        labels, forward, reverse, mode = ui.get_frame_conf()
        assert labels == baseline[0] + list(native) and mode == baseline[3]
        assert all(forward[k] == v for k, v in baseline[1].items())
        assert all(reverse[k] == v for k, v in baseline[2].items())
        assert [forward[i] for i in range(len(labels) - 4, len(labels))] == list(value_order)
        options = ui.get_frame_item_data_new()
        assert options[-4:] == [dict(name=name, value=value, locked=False) for name, value in zip(native, value_order)]

        def apply_choice(key, value):
            assert key == 'frame' and scope['FRAME_RATE_DATA'].data[value + 1]['frame'] == rates[value]
            owner.user_settings['quality'].set(key, value)
            owner.set_frame_rate(owner.adjust_fps_and_apply_frame_prediction(owner.get_default_frame()))

        ui.on_setting_quality_detail = apply_choice
        for value in value_order + (4,):
            item = next(entry for entry in options if entry['value'] == value)
            ui.on_setting_frame_clicked_new(NS(data={'key': 'frame'}), None, NS(data=item))
            assert owner.setting_frame_rate == rates[value]
        ui_cases += 1
    print(json.dumps({'uiCases': ui_cases, 'engineCases': engine_cases, 'passed': True}))


if __name__ == '__main__':
    verify(Path(sys.argv[1]))
