#!/usr/bin/env python3
"""The installer's font: the PC's own text mode, from the copy in Linux (lib/fonts/font_8x16.c).

    vga-font.py font_8x16.c OUT.bdf

Every pixel becomes two by two, for the screens of today: 16 by 32, so 1280x800 has 80 by 25 characters.
"""
import re, sys

text = re.sub(r"/\*.*?\*/", "", open(sys.argv[1], encoding="latin-1").read().split("fontdata_8x16", 1)[1], flags=re.S)
data = [int(n, 16) for n in re.findall(r"0x[0-9a-fA-F]{2}\b", text)]
assert len(data) == 256 * 16, len(data)
low = " ☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼"
chars = {}
for code in range(1, 256):
    c = low[code] if code < 32 else "⌂" if code == 127 else bytes([code]).decode("cp437")
    chars[ord(c)] = data[code * 16:code * 16 + 16]
with open(sys.argv[2], "w") as f:
    f.write("STARTFONT 2.1\nFONT -linux-VGA-Medium-R-Normal--32-320-72-72-C-160-ISO10646-1\nSIZE 32 72 72\nFONTBOUNDINGBOX 16 32 0 -8\n"
            'STARTPROPERTIES 9\nFAMILY_NAME "VGA"\nWEIGHT_NAME "Medium"\nSLANT "R"\nPIXEL_SIZE 32\nSPACING "C"\nCHARSET_REGISTRY "ISO10646"\n'
            f'CHARSET_ENCODING "1"\nFONT_ASCENT 24\nFONT_DESCENT 8\nENDPROPERTIES\nCHARS {len(chars)}\n')
    for c, rows in sorted(chars.items()):
        f.write(f"STARTCHAR U+{c:04X}\nENCODING {c}\nSWIDTH 500 0\nDWIDTH 16 0\nBBX 16 32 0 -8\nBITMAP\n")
        for row in rows:
            f.write(2 * f"{int(''.join(b * 2 for b in f'{row:08b}'), 2):04X}\n")
        f.write("ENDCHAR\n")
    f.write("ENDFONT\n")
