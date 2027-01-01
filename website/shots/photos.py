"""Photos for the demo, all in the public domain (CC0) unless it says something else:

- people are from StockSnap (https://stocksnap.io/license) and PxHere, only adults, in clothes for every day,
- Brazil is from PxHere, where the page of each photo says that it is CC0 (https://pxhere.com/en/photo/<number>),
- the others are views out of panoramas of Poly Haven (https://polyhaven.com),
- “Serra” was taken by the maintainer of BYO/OS, and is next to this file.

    python3 photos.py <folder>
"""
import io, shutil, sys, urllib.request
from pathlib import Path
import numpy as np
from PIL import Image

# The newest first. Without an address, it is in the folder `photos`.
PHOTOS = [
    ("Cable Car", "https://c.pxhere.com/photos/02/9c/rio_view_from_sugarloaf_stunning_corcovado_views_of_corcovado_outlook_view_landmark-1292396.jpg!d"),
    ("All of Us", "https://c.pxhere.com/images/5e/62/402953eeac68b16bcd193ff98767-1449059.jpg!d"),
    ("Blue Doors", "https://c.pxhere.com/photos/64/73/paraty_rio_de_janeiro_architecture_colonial_historic_centre_high_tide_eventide-709292.jpg!d"),
    ("Iguaçu", "https://c.pxhere.com/photos/9b/af/iguazu_cascade_falls_waterfall_brazil-975261.jpg!d"),
    ("On the Trail", "https://cdn.stocksnap.io/img-thumbs/960w/hiking-couple_BF7WW6HVDH.jpg"),
    ("Lençóis Maranhenses", "https://c.pxhere.com/photos/f6/ef/dune_sand_maranhao_brazilwood_travel_wild_len_ois_sky-1288118.jpg!d"),
    ("Toucan", "https://c.pxhere.com/photos/ab/cb/parque_bird_eye_nature_landscape_aves_floresta_tucano-129285.jpg!d"),
    ("Coffee Outside", "https://cdn.stocksnap.io/img-thumbs/960w/senior-couple_NEF1JD2TQY.jpg"),
    ("Pelourinho", "https://c.pxhere.com/photos/2e/9a/brazil_bahia_de_todos_los_santos_place_pelorinho_tourism_pillory_salvador_de_bahia-668627.jpg!d"),
    ("Serra", None),
    ("Breakfast", "https://cdn.stocksnap.io/img-thumbs/960w/couple-cooking_DZNZLL4BMB.jpg"),
    ("Ipanema", "https://c.pxhere.com/photos/27/4c/beach_rio_de_janeiro_sol_summer_sunset_brazil_landscape_mar-821853.jpg!d"),
    ("After Work", "https://cdn.stocksnap.io/img-thumbs/960w/male-friends_HFWBLKKCXV.jpg"),
    ("Bicycle in Paraty", "https://c.pxhere.com/photos/73/77/paraty_bike_colonial_architecture_stone_street_simple_life_simplicity-994112.jpg!d"),
    ("At the Studio", "https://cdn.stocksnap.io/img-thumbs/960w/black-portrait_T8VNJRQH7F.jpg"),
    ("Lagoon in the Dunes", "https://c.pxhere.com/photos/df/9a/dune_sand_maranhao_brazilwood_travel_wild_len_ois_sky-1288113.jpg!d"),
    ("Concert", "https://cdn.stocksnap.io/img-thumbs/960w/people-man_191P2Z8N6I.jpg"),
    ("Copacabana", "https://c.pxhere.com/photos/1c/0b/rio_view_from_sugarloaf_copacabana_stunning_overlooking_copacabana_outlook_view_impressive-1292290.jpg!d"),
    ("The Tent", "https://cdn.stocksnap.io/img-thumbs/960w/couple-tent_A7PZXM1TCK.jpg"),
    ("Last Light", "https://c.pxhere.com/photos/db/b2/lencois_dunes_sand_lagoon_nature_landscape_orange_sky_evening_sky-685666.jpg!d"),
    ("On the Steps", "https://cdn.stocksnap.io/img-thumbs/960w/girl-portrait_J5WDVQRQ6Y.jpg"),
    ("The Boat", "https://c.pxhere.com/photos/a2/a3/boat_beach_mar_stones_blue_sky_paraty_brazil-994142.jpg!d"),
    ("Listening", "https://cdn.stocksnap.io/img-thumbs/960w/elderly-exercise_7SV0AO7OFG.jpg"),
    ("Two Gentlemen", "https://cdn.stocksnap.io/img-thumbs/960w/people-old_PE2UEI7J6P.jpg"),
    ("Santa Rita", "https://c.pxhere.com/photos/e6/ee/paraty_river_jnaeior_church_street_waterlogged_tide_brazil_city-690446.jpg!d"),
    ("Winter Coat", "https://cdn.stocksnap.io/img-thumbs/960w/woman-urban_RINKTXXV3I.jpg"),
    ("Shaved Ice", "https://cdn.stocksnap.io/img-thumbs/960w/people-cup_9Q6TUIRBJR.jpg"),
    ("Over the Tracks", "https://cdn.stocksnap.io/img-thumbs/960w/woman-joyful_OLCBV28IST.jpg"),
    ("Second Day", "https://cdn.stocksnap.io/img-thumbs/960w/friends-hiking_WQE4AZ2BPU.jpg"),
    ("Evening", "https://cdn.stocksnap.io/img-thumbs/960w/group-friends_YBGQFVYDDC.jpg"),
    ("In the Clouds", "https://cdn.stocksnap.io/img-thumbs/960w/people-nature_M93Z01SJAF.jpg"),
    ("Devil’s Throat", "https://c.pxhere.com/photos/de/c5/iguaz_waterfalls_waterfall_water_wall_iguazu_water_river_roar_spray-1239251.jpg!d"),
]

# Which one, where it looks at in degrees, and what the file is called
VIEWS = [
    ("alps_field", 140, 6, "Valley"), ("autumn_park", 160, 6, "October"), ("kiara_1_dawn", 180, 8, "Before Sunrise"), ("sunflowers", 120, 6, "Clouds"),
    ("lilienstein", 120, 8, "Table Mountain"), ("venice_sunset", 0, 7, "Lagoon"),
]

ORDER = [name for name, _ in PHOTOS] + [v[3] for v in VIEWS]

def main(folder):
    folder.mkdir(parents=True, exist_ok=True)
    for name, address in PHOTOS:
        target = folder / f"{name}.jpg"
        if target.exists():
            continue
        if not address:
            shutil.copy(Path(__file__).parent / "photos" / target.name, target)
            continue
        request = urllib.request.Request(address, headers={"User-Agent": "website-build"})
        target.write_bytes(urllib.request.urlopen(request, timeout=60).read())
    last, source = None, None
    for name, yaw, pitch, title in VIEWS:
        target = folder / f"{title}.jpg"
        if target.exists():
            continue
        if name != last:
            request = urllib.request.Request(f"https://dl.polyhaven.org/file/ph-assets/HDRIs/extra/Tonemapped%20JPG/{name}.jpg", headers={"User-Agent": "website-build"})
            source, last = np.asarray(Image.open(io.BytesIO(urllib.request.urlopen(request, timeout=90).read())).convert("RGB")), name
        high, wide = source.shape[:2]
        w, h = 2400, 1600
        f = w / 2 / np.tan(np.radians(37))
        x, y = np.meshgrid(np.arange(w) - w / 2, np.arange(h) - h / 2)
        p = np.radians(pitch)
        down, ahead = y * np.cos(p) - f * np.sin(p), y * np.sin(p) + f * np.cos(p)
        u = ((np.arctan2(x, ahead) + np.radians(yaw)) / (2 * np.pi) + 0.5) % 1 * wide
        v = np.clip((np.arctan2(down, np.hypot(x, ahead)) / np.pi + 0.5) * high, 0, high - 1)
        Image.fromarray(source[v.astype(int), u.astype(int) % wide]).save(target, quality=90)

if __name__ == "__main__":
    main(Path(sys.argv[1]))
