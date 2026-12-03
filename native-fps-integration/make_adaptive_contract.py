"""Extract reviewed function templates; no game file is opened for writing.

Run after build_v04.py has generated the reviewed fever modules.  The emitted
contract contains individual functions only, never a complete game module.
"""
import base64
import json
from pathlib import Path

from neox_marshal import Reader, read_module

HERE = Path(__file__).resolve().parent
TARGETS = {
    'manager': [
        'SettingManager.init_preset_render_qualities',
        'SettingManager.get_default_frame',
        'SettingManager.adjust_fps_and_apply_frame_prediction',
        'SettingManager.set_frame_rate',
        'SettingManager.get_setting_frame_rate',
        'SettingManager.get_default_frame_rate_index',
    ],
    'panel': [
        'PanelSetting.get_frame_conf',
        'PanelSetting.get_frame_item_data_new',
        'PanelSetting.on_setting_frame_clicked_new',
    ],
}


def functions(path):
    data = path.read_bytes()
    _, records = read_module(data)
    result = {}
    targets = {name for names in TARGETS.values() for name in names}
    for offset, size, node in records:
        name = node.fields['qualname'].value
        if name not in targets:
            continue
        if name in result:
            raise ValueError('duplicate function: ' + str(name))
        result[name] = (data[offset + 4:offset + 4 + size], node.fields['qualname'].end)
    return result


def with_layout(entry):
    original = base64.b64decode(entry['original'])
    reader = Reader(original)
    fields = reader.read().fields
    assert reader.pos == len(original)
    assert fields['linetable'].start == entry['originalLineOffset'] + 4
    entry['originalLineTableEnd'] = fields['linetable'].end
    if entry['edited']:
        patched = base64.b64decode(entry['patched'])
        reader = Reader(patched)
        padding = reader.read().fields['consts'].children[-1]
        assert reader.pos == len(patched)
        assert type(padding.value) is bytes and not any(padding.value) and patched[padding.start] == 0x7b
        entry['patchedPadding'] = padding.start
    return entry


def main():
    output = {'version': 1, 'modules': {}}
    path = HERE / 'adaptive-contract.json'
    # Keep the separately reviewed 1106 function when regenerating the
    # original profile; the two game versions have different prediction code.
    if path.exists():
        existing = json.loads(path.read_text(encoding='utf-8'))
        for key, name in (
                ('prediction20261106', 'SettingManager.adjust_fps_and_apply_frame_prediction'),
                ('startup20261119', 'SettingManager.init_preset_render_qualities')):
            if key in existing:
                extra = existing[key]
                if extra.get('name') != name:
                    raise ValueError('invalid reviewed contract: ' + key)
                output[key] = with_layout(extra)
        if 'currentModules' in existing:
            output['currentModules'] = existing['currentModules']
    for module, names in TARGETS.items():
        original = functions(HERE / 'generated' / (module + '.original.raw'))
        patched = functions(HERE / 'generated' / (module + '.v04.raw'))
        entries = []
        for name in names:
            before, before_line = original[name]
            after, after_line = patched[name]
            if len(before) != len(after):
                raise ValueError('function size changed: ' + name)
            entries.append(with_layout({
                'name': name,
                'original': base64.b64encode(before).decode('ascii'),
                'originalLineOffset': before_line,
                'patched': base64.b64encode(after).decode('ascii'),
                'patchedLineOffset': after_line,
                'edited': before != after,
            }))
        output['modules'][module] = entries
    path.write_text(json.dumps(output, ensure_ascii=False, separators=(',', ':')) + '\n', encoding='utf-8')
    print('Wrote', path)


if __name__ == '__main__':
    main()
