"""Build the current frame-function contracts from two reviewed stock modules."""

import argparse
import base64
import copy
import json
from pathlib import Path

from build_native240 import compile_fragments, patch_function
from make_adaptive_contract import TARGETS, with_layout
from neox_marshal import Reader, read_module

MODULES = {
    'manager': {
        'edits': {
            'SettingManager.init_preset_render_qualities': {'prefix': 'initialize_mapping_v04'},
            'SettingManager.get_default_frame': {'prefix': 'direct_saved_frame_compact'},
        },
        'checks': ['SettingManager.get_normal_frame_rate_index', 'SettingManager.is_in_casual_frame_scene',
                   'SettingManager.get_casual_frame_setting'],
    },
    'panel': {
        'edits': {'PanelSetting.get_frame_conf': {'suffix': 'append_ui_v04'}},
        'checks': ['PanelSetting._is_frame_locked'],
    },
}


def template(name, original, patched):
    def line(data):
        reader = Reader(data)
        node = reader.read()
        if reader.pos != len(data):
            raise ValueError('Unexpected trailing function data: ' + name)
        return node.fields['qualname'].end

    return with_layout({
        'name': name,
        'original': base64.b64encode(original).decode('ascii'),
        'originalLineOffset': line(original),
        'patched': base64.b64encode(patched).decode('ascii'),
        'patchedLineOffset': line(patched),
        'edited': original != patched,
    })


def build_module(kind, path, fragments):
    raw = path.read_bytes()
    name, records = read_module(raw)
    expected = 'SettingManager' if kind == 'manager' else 'ui.PanelSetting'
    if name != expected:
        raise ValueError('Unexpected module: ' + name)
    rules = MODULES[kind]
    output = []
    for name in TARGETS[kind] + rules['checks']:
        matches = [(pos, size) for pos, size, node in records if node.fields['qualname'].value == name]
        if len(matches) != 1:
            raise ValueError('Expected one function definition: ' + name)
        pos, size = matches[0]
        original = raw[pos+4:pos+4+size]
        options = rules['edits'].get(name)
        if options:
            minimum = patch_function(original, fragments, **options)
            room = len(original) - len(minimum)
            if room < 5:
                raise ValueError('Function cannot retain its original size: ' + name)
            patched = patch_function(original, fragments, padding=room - 5, **options)
            if len(patched) != len(original):
                raise ValueError('Function record size changed: ' + name)
        else:
            patched = original
        output.append(template(name, original, patched))
    return output


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('manager', type=Path)
    parser.add_argument('panel', type=Path)
    parser.add_argument('baseline', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    contract = json.loads(args.baseline.read_text(encoding='utf-8'))
    fragments = compile_fragments()
    if 'previousCurrentModules' not in contract:
        contract['previousCurrentModules'] = copy.deepcopy(contract['currentModules'])
    contract['currentModules'] = {module: build_module(module, getattr(args, module), fragments)
                                  for module in MODULES}
    args.output.write_text(json.dumps(contract, ensure_ascii=False, separators=(',', ':')) + '\n', encoding='utf-8')


if __name__ == '__main__':
    main()
