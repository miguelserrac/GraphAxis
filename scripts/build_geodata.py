#!/usr/bin/env python3
"""Genera los datos cartográficos incluidos en GraphAxis.

Fuente: Natural Earth (dominio público), repositorio nvkelso/natural-earth-vector.
Solo se ejecuta para actualizar los datos: la aplicación nunca descarga nada.

    python3 scripts/build_geodata.py             # descarga la versión fijada
    python3 scripts/build_geodata.py --from DIR  # usa los GeoJSON de DIR

Formato, común a los tres archivos: enteros LEB128, con zigzag si llevan signo,
y textos UTF-8 precedidos de su longitud.
  world110.bin, world50.bin  «GXW1», pasos por grado, polígonos de tierra
                             (anillos: exterior y huecos) y líneas de frontera.
                             Cada punto se guarda como diferencia con el anterior.
  places.bin                 «GXP1», países y ciudades.
"""
import argparse
import json
import pathlib
import unicodedata
import urllib.request

VERSION = "v5.1.2"
URL = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/{}/geojson/{}.geojson"
OUT = pathlib.Path(__file__).resolve().parent.parent / "crates/graphaxis-geo/data"


def uint(n):
    out = bytearray()
    while n > 127:
        out.append(n & 127 | 128)
        n >>= 7
    out.append(n)
    return bytes(out)


def sint(n):
    return uint(n * 2 if n >= 0 else -n * 2 - 1)


def text(s):
    b = s.encode()
    return uint(len(b)) + b


def line(points, steps, closed):
    """Puntos cuantizados sin repeticiones. El cierre de un anillo se omite."""
    q = [(round(x * steps), round(y * steps)) for x, y in points]
    q = [p for i, p in enumerate(q) if i == 0 or p != q[i - 1]]
    if closed and len(q) > 1 and q[0] == q[-1]:
        q.pop()
    if len(q) < (3 if closed else 2):
        return None
    out, last = [uint(len(q))], (0, 0)
    for p in q:
        out += [sint(p[0] - last[0]), sint(p[1] - last[1])]
        last = p
    return b"".join(out)


def world(load, scale, steps):
    polygons, borders = [], []
    for f in load(f"ne_{scale}_land")["features"]:
        g = f["geometry"]
        for poly in g["coordinates"] if g["type"] == "MultiPolygon" else [g["coordinates"]]:
            rings = [line(r, steps, True) for r in poly]
            if rings[0]:
                rings = [r for r in rings if r]
                polygons.append(uint(len(rings)) + b"".join(rings))
    for f in load(f"ne_{scale}_admin_0_boundary_lines_land")["features"]:
        g = f["geometry"]
        for part in g["coordinates"] if g["type"] == "MultiLineString" else [g["coordinates"]]:
            x = line(part, steps, False)
            if x:
                borders.append(x)
    return b"".join(
        [b"GXW1", uint(steps), uint(len(polygons)), *polygons, uint(len(borders)), *borders]
    )


def fold(s):
    s = unicodedata.normalize("NFD", s.lower())
    return "".join(c for c in s if not unicodedata.combining(c))


def names(first, others):
    """Nombres distintos, con el principal delante."""
    out, seen = [first], {fold(first)}
    for n in others:
        n = (n or "").strip()
        if n and n != "-99" and fold(n) not in seen:
            seen.add(fold(n))
            out.append(n)
    return out


# Nombre habitual donde Natural Earth usa otro, y formas corrientes que no trae.
USUAL = {
    "CHN": ("China", "China"),
    "TWN": ("Taiwán", "Taiwan"),
    "SWZ": ("Esuatini", "Eswatini"),
    "CZE": ("Chequia", "Czechia"),
    "USA": ("Estados Unidos", "United States"),
}
EXTRA = {
    "USA": ["EE. UU.", "EEUU", "EUA", "U.S.", "America"],
    "GBR": ["UK", "Great Britain", "Gran Bretaña"],
    "ARE": ["UAE", "EAU", "Emiratos Árabes"],
    "NLD": ["Holanda", "Holland", "The Netherlands"],
    "SWZ": ["Suazilandia", "Swaziland"],
    "CZE": ["República Checa"],
    "TUR": ["Türkiye"],
    "MMR": ["Burma"],
    "CIV": ["Costa de Marfil", "Ivory Coast"],
    "VAT": ["Vaticano"],
    "MKD": ["Macedonia"],
    "COD": ["DRC", "RDC", "Congo-Kinshasa", "Congo"],
    "COG": ["Congo-Brazzaville", "Congo"],
    "KOR": ["Corea", "Korea"],
    "PRK": ["Corea", "Korea"],
}


def places(load):
    countries, index = [], {}
    for f in load("ne_10m_admin_0_countries")["features"]:
        p = f["properties"]
        code = lambda *keys: next((p[k] for k in keys if p[k] not in ("-99", None, "")), "")
        a2, a3 = code("ISO_A2_EH", "ISO_A2"), code("ISO_A3_EH", "ISO_A3", "ADM0_A3")
        if p["ADM0_A3"] == "KOS":
            a2, a3 = "XK", "XKX"
        # Bases y territorios en disputa sin código propio.
        if not a2:
            continue
        es, en = p["NAME_ES"] or p["NAME"], p["NAME_EN"] or p["NAME"]
        alias = [p[k] for k in ("NAME_ES", "NAME_EN", "NAME", "NAME_LONG", "ADMIN", "FORMAL_EN")]
        alias += EXTRA.get(p["ADM0_A3"], [])
        es, en = USUAL.get(p["ADM0_A3"], (es, en))
        index[p["ADM0_A3"]] = len(countries)
        countries.append((a2, a3, es, en, names(es, [en] + alias)[1:], p["LABEL_Y"], p["LABEL_X"]))
    cities = []
    for f in load("ne_10m_populated_places")["features"]:
        p = f["properties"]
        k = index.get(p["ADM0_A3"])
        if k is None:
            continue
        name = p["NAME"]
        alias = [p["NAME_EN"], p["NAMEASCII"], *(p["NAMEALT"] or "").split("|")]
        es = p["NAME_ES"] or name
        cities.append((es, names(es, [name] + alias)[1:], k, p["ADM1NAME"] or "",
                       max(p["POP_MAX"], 0), p["ADM0CAP"] == 1, p["LATITUDE"], p["LONGITUDE"]))
    cities.sort(key=lambda c: (-c[4], c[0], c[2]))
    deg = lambda x: sint(round(x * 10000))
    out = [b"GXP1", uint(len(countries))]
    for a2, a3, es, en, alias, lat, lon in countries:
        out += [text(a2), text(a3), text(es), text(en), uint(len(alias)), *map(text, alias)]
        out += [deg(lat), deg(lon)]
    out.append(uint(len(cities)))
    for name, alias, k, region, pop, capital, lat, lon in cities:
        out += [text(name), uint(len(alias)), *map(text, alias), uint(k), text(region)]
        out += [uint(pop * 2 + capital), deg(lat), deg(lon)]
    return b"".join(out)


def main():
    a = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    a.add_argument("--from", dest="source", type=pathlib.Path)
    source = a.parse_args().source

    def load(name):
        if source:
            return json.loads((source / f"{name}.geojson").read_text(encoding="utf-8"))
        with urllib.request.urlopen(URL.format(VERSION, name)) as r:
            return json.load(r)

    OUT.mkdir(parents=True, exist_ok=True)
    for name, data in [
        ("world110.bin", world(load, "110m", 100)),
        ("world50.bin", world(load, "50m", 1000)),
        ("places.bin", places(load)),
    ]:
        (OUT / name).write_bytes(data)
        print(f"{name}: {len(data):,} bytes")


if __name__ == "__main__":
    main()
