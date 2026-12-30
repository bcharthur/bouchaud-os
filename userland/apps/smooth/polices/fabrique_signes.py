"""Fabrique `signes.ttf` : les dessins de Fluent System Icons (MIT) aux codes de Segoe Fluent Icons.

  PYTHONPATH=<fonttools> python3 fabrique_signes.py FluentSystemIcons-Regular.ttf FluentSystemIcons-Regular.json signes.ttf

Les vues de Smooth nomment leurs signes par ces codes ; la police de Microsoft n'est pas redistribuable.
"""
import json
import sys

from fontTools import subset
from fontTools.ttLib import TTFont

SIGNES = {
    0xE713: "settings", 0xE721: "search", 0xE72C: "arrow_clockwise",
    0xEB5E: "wifi_off", 0xE872: "wifi_4", 0xE873: "wifi_3", 0xE874: "wifi_2", 0xE701: "wifi_1",
    0xE839: "plug_connected", 0xF384: "globe_off", 0xE702: "bluetooth",
    0xE992: "speaker_0", 0xE993: "speaker_0", 0xE994: "speaker_1", 0xE995: "speaker_2", 0xE74F: "speaker_mute",
    0xE7E8: "power", 0xE72E: "lock_closed", 0xE708: "weather_moon", 0xE917: "sleep", 0xE777: "arrow_sync", 0xF3B1: "sign_out",
    0xF5B0: "play", 0xF8AE: "pause", 0xF8AD: "next", 0xF8AC: "previous",
    0xEA8F: "alert", 0xE787: "calendar", 0xE710: "add", 0xE896: "arrow_download", 0xE74D: "delete",
    0xE718: "pin", 0xE77A: "pin_off", 0xE711: "dismiss", 0xE73E: "checkmark",
    0xE76C: "chevron_right", 0xE76B: "chevron_left", 0xE70D: "chevron_down", 0xE70E: "chevron_up",
    0xE72B: "arrow_left", 0xE72A: "arrow_right",
    0xE8B7: "folder", 0xE8A5: "document", 0xE774: "globe", 0xE8EF: "calculator", 0xE8C8: "copy", 0xE77F: "clipboard_paste",
    0xE722: "camera", 0xE720: "mic", 0xEC54: "mic_off", 0xE706: "weather_sunny", 0xF08C: "weather_moon",
    0xE916: "timer", 0xE823: "clock", 0xE950: "developer_board", 0xEEA0: "ram", 0xEDA2: "hard_drive", 0xE88E: "usb_stick",
    0xE968: "router", 0xE88A: "live", 0xE705: "shield_lock", 0xE709: "airplane", 0xE793: "dark_theme", 0xE9E9: "options",
    0xE7F6: "headphones", 0xE7F5: "speaker_box", 0xE765: "keyboard", 0xE962: "cursor", 0xE7FC: "games", 0xE8EA: "phone",
    0xE77B: "person", 0xE771: "paint_brush", 0xE71D: "apps", 0xE7C4: "window_multiple", 0xE90E: "panel_bottom",
    0xF246: "grid_circles", 0xE946: "info", 0xE71B: "link", 0xEA18: "shield", 0xE8B9: "image", 0xE8D2: "text_font",
    0xE712: "more_horizontal", 0xEC0A: "leaf_one", 0xEC4A: "gauge", 0xE943: "code", 0xE80F: "home",
    0xE7B3: "eye", 0xED1A: "eye_off", 0xE8A7: "open", 0xF272: "target", 0xE9D5: "task_list_ltr", 0xF0E3: "clipboard",
    0xE945: "flash", 0xE7F4: "desktop", 0xE707: "location", 0xEC15: "cast", 0xEF3C: "eyedropper", 0xE776: "accessibility",
    0xE70F: "edit", 0xED14: "qr_code", 0xE8D7: "key", 0xE71A: "stop",
}
NIVEAUX = [f"battery_{n}" for n in range(11)]
for codes, noms in (
    ([0xE850 + n for n in range(10)] + [0xE83F], NIVEAUX),
    ([0xE863 + n for n in range(9)] + [0xEA94, 0xEA95], ["battery_saver"] * 11),
    ([0xE85A + n for n in range(9)] + [0xE83E, 0xEA93], [f"battery_charge_{n}" for n in range(11)]),
):
    SIGNES.update(zip(codes, noms))


def main():
    source, table, sortie = sys.argv[1:]
    codes = json.load(open(table, encoding="utf-8"))
    police = TTFont(source)
    ou = police.getBestCmap()
    voulus = {}
    for code, nom in SIGNES.items():
        dessin = next((codes[k] for t in (20, 24, 16, 28) if (k := f"ic_fluent_{nom}_{t}_regular") in codes), None)
        if dessin is None:
            raise SystemExit(f"signe absent : {nom}")
        voulus[code] = ou[dessin]
    o = subset.Options()
    o.name_IDs, o.layout_features, o.hinting, o.notdef_outline = ["*"], [], False, False
    s = subset.Subsetter(o)
    s.populate(glyphs=set(voulus.values()))
    s.subset(police)
    for t in police["cmap"].tables:
        t.cmap = dict(voulus)
    police.save(sortie)
    print(f"SIGNES_OK n={len(voulus)}")


main()
