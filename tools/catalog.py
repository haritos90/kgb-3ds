"""Prints server/catalog.tsv from the games catalogue (games.json).

Usage: python3 -I tools/catalog.py games.json > server/catalog.tsv
"""
import datetime
import json
import sys

BASE_KINDS = ("game", "virtual_console", "demo", "dsiware")
ADDON_KIND = "addon"
EPOCH = datetime.date(1970, 1, 1)
# 3dsdb flag for a record that describes another release.
OTHER_RELEASE = "product_serial_sources_disagree"
# Joins the keys of one cell.
SEPARATOR = "|"
# Each key with 3dsdb's words for it, in every eShop language.
GENRES = {
    "action": ("Action", "アクション", "액션", "動作", "Aktion", "Acción", "Azione"),
    "adventure": ("Adventure", "アドベンチャー", "어드벤처", "冒險", "Abenteuer", "Aventure", "Aventura", "Avventura",
                  "Avonturenspel"),
    "arcade": ("Arcade", "アーケード", "아케이드", "Arkade"),
    "board": ("Board Game", "テーブル", "Brettspiel", "보드"),
    "communication": ("Communication", "コミュニケーション", "커뮤니케이션", "交流"),
    "education": ("Education", "学習", "Study", "학습", "學習", "Éducation"),
    "fighting": ("Fighting", "格闘", "격투", "格鬥"),
    "lifestyle": ("Lifestyle", "Estilo de vida", "Mode de vie", "Style de vie"),
    "multiplayer": ("Multiplayer", "Multigiocatore", "對應多人遊戲"),
    "music": ("Music", "音楽", "음악", "音樂", "Musique"),
    "party": ("Party", "파티", "派對"),
    "platformer": ("Platformer", "プラットフォーマー", "平台遊戲", "Plattformer"),
    "puzzle": ("Puzzle", "パズル", "퍼즐", "益智", "Réflexion", "Puzle", "Puzzelspel"),
    "racing": ("Racing", "レース", "레이싱", "競速"),
    "rpg": ("RPG", "ロールプレイング", "角色扮演"),
    "shooter": ("Shooter", "シューティング", "슈팅", "射擊", "First-Person Shooter", "第一人稱射擊"),
    "simulation": ("Simulation", "シミュレーション", "시뮬레이션", "模擬"),
    "sports": ("Sports", "スポーツ", "스포츠", "Sport", "運動", "Esport"),
    "strategy": ("Strategy", "ストラテジー", "전략", "策略"),
    "training": ("Training", "トレーニング", "트레이닝", "訓練"),
    "utility": ("Utility", "実用", "System Tool", "실용", "實用", "Practical"),
}
FEATURES = {
    "online": ("Supports Internet Play", "Supports Online Play", "インターネット対応", "인터넷 대응", "對應網路",
               "ネットワーク対応", "Internet-Spiel wird unterstützt", "Supporta il gioco via Internet",
               "Compatible con el juego a través de internet", "En ligne", "WIFI"),
    "online_only": ("Internet Required", "Online Play Only", "インターネット専用", "網路專用"),
    "local": ("Supports Local Play", "ローカルプレイ対応", "로컬 플레이 대응", "對應鄰近主機連線遊戲",
              "Lokales Spiel wird unterstützt", "Mode multijoueur local", "Compatible con el modo de juego local",
              "Supporta la modalità wireless"),
    "download_play": ("Supports Download Play", "ダウンロードプレイ対応", "다운로드 플레이 대응", "對應下載遊戲"),
    "streetpass": ("Supports StreetPass", "すれちがい通信対応", "엇갈림 통신 대응", "對應瞬間交錯通訊",
                   "StreetPass wird unterstützt", "StreetPass", "Supporta StreetPass", "Compatible con StreetPass",
                   "Ondersteunt StreetPass"),
    "spotpass": ("Supports SpotPass", "いつの間に通信対応", "어느새 통신 대응", "對應悄悄通訊", "SpotPass wird unterstützt",
                 "SpotPass", "Supporta SpotPass", "Compatible con SpotPass", "Ondersteunt SpotPass"),
    "nintendo_network": ("Nintendo Network",),
    "mii": ("Mii",),
    "amiibo": ("amiibo",),
    "new_3ds": ("Enhanced for New 3DS", "New 3DS対応", "New 3DS대응", "Verbessert für New 3DS"),
    "circle_pad_pro": ("Circle Pad Pro", "3DS拡張スライドパッド"),
    "ds_wireless": ("Supports DS Wireless Play", "DSワイヤレスプレイ対応", "Mode multijoueur sans fil DS",
                    "Comp. con el modo inalámbrico DS"),
    "ds_download_play": ("Supports DS Download Play", "DSダウンロードプレイ対応"),
}
PLATFORMS = {
    "card_download": ("Nintendo 3DS Retail/Download", "Nintendo 3DS (Card/Download)", "3DSカード/ダウンロードソフト",
                      "3DS 카드/다운로드 소프트웨어", "Nintendo 3DS (Karte/Download)", "Nintendo 3DS (carte/téléch.)",
                      "Nintendo 3DS (tarjeta/descarga)", "Nintendo 3DS (scheda/scaric.)", "Nintendo 3DS (Cartão/Dwnld.)",
                      "New 3DS Retail/Download", "New 3DS (Card/Download)", "New 3DSカード/ダウンロードソフト"),
    "card": ("Nintendo 3DS Retail Only", "Nintendo 3DS (Card)", "ニンテンドー3DSカードソフト", "닌텐도 3DS 패키지",
             "Nintendo 3DS 盒裝", "Nintendo 3DS (Karte)", "Nintendo 3DS (carte)"),
    "download": ("Nintendo 3DS Download Only", "Nintendo 3DS (Download)", "ニンテンドー3DSダウンロードソフト",
                 "닌텐도 3DS 다운로드", "Nintendo 3DS (téléchargement)", "Nintendo 3DS 下載", "Nintendo 3DS (scaricabile)",
                 "Nintendo 3DS (descarga)", "Juego descargable", "New 3DS Download Only", "New 3DS (Download)",
                 "New 3DSダウンロードソフト", "Nintendo DSiWare", "ニンテンドーDSiウェア", "닌텐도 DSiWare"),
    "nes": ("NES", "ファミリーコンピュータ", "패밀리컴퓨터"),
    "snes": ("Super Nintendo", "スーパーファミコン"),
    "game_boy": ("Game Boy", "GAME BOY", "ゲームボーイ", "게임보이"),
    "game_boy_color": ("Game Boy Color", "GAME BOY COLOR", "ゲームボーイカラー", "게임보이 컬러"),
    "game_boy_advance": ("Game Boy Advance", "ゲームボーイアドバンス"),
    "game_gear": ("Game Gear", "ゲームギア"),
    "pc_engine": ("PCエンジン",),
}
LANGUAGES = ("en", "ja", "fr", "de", "it", "es", "nl", "pt", "ru", "ko", "zh")


def version(raw):
    if not 0 <= raw < 0xFFFF:
        raise ValueError(f"version out of range: {raw}")
    return f"{raw >> 10}.{(raw >> 4) & 63}.{raw & 15}"


def clean(text):
    return " ".join(text.split())


def newest(titles, ids):
    raws = [titles[i]["latest_version"]["raw"] for i in ids if i in titles]
    return version(max(raws)) if raws else ""


def released(entry):
    """Days from 1970 to the eShop release date; empty when unknown or another release's."""
    text = (entry.get("metadata_3dsdb") or {}).get("release_date_on_eshop")
    if not text or OTHER_RELEASE in entry["quality_flags"]:
        return ""
    return str((datetime.date.fromisoformat(text) - EPOCH).days)


def keys(words, table):
    """The keys of `table` that any of `words` names, in table order."""
    return SEPARATOR.join(key for key, names in table.items() if any(word in names for word in words))


def store(entry):
    """Genres, features, languages and platform; empty when another release's."""
    meta = entry.get("metadata_3dsdb") or {}
    if OTHER_RELEASE in entry["quality_flags"]:
        return "", "", "", ""
    languages = SEPARATOR.join(code for code in LANGUAGES if code in (meta.get("languages") or []))
    platform = keys([meta.get("platform_name")], PLATFORMS)
    return keys(meta.get("genres") or [], GENRES), keys(meta.get("features") or [], FEATURES), languages, platform


def base_rows(titles):
    for title, entry in titles.items():
        if entry["kind"] in BASE_KINDS:
            relations = entry["relationships"]
            updates, dlc = newest(titles, relations["updates"]), newest(titles, relations["dlc"])
            yield title, entry["kind"], updates, dlc, released(entry), *store(entry), clean(entry["name"] or "")


def addon_rows(titles):
    orphans = {}
    for title, entry in titles.items():
        if entry["kind"] in ("update", "dlc") and not entry["relationships"]["base_titles"]:
            orphans.setdefault(title[8:], []).append((entry["kind"], title))
    for found in orphans.values():
        updates = [title for kind, title in found if kind == "update"]
        dlcs = [title for kind, title in found if kind == "dlc"]
        named = titles[(updates or dlcs)[0]]["name"]
        empty = ("",) * 5
        yield (updates or dlcs)[0], ADDON_KIND, newest(titles, updates), newest(titles, dlcs), *empty, clean(named or "")


def rows(catalogue):
    titles = catalogue["titles"]
    found = sorted([*base_rows(titles), *addon_rows(titles)])
    lows = [row[0][8:] for row in found]
    if len(set(lows)) != len(lows):
        raise ValueError("two titles share a low half")
    return found


def main(path):
    with open(path, encoding="utf-8") as file:
        catalogue = json.load(file)
    print("title\tkind\tupdate\tdlc\treleased\tgenres\tfeatures\tlanguages\tplatform\tname")
    for row in rows(catalogue):
        print("\t".join(row))


if __name__ == "__main__":
    main(sys.argv[1])
