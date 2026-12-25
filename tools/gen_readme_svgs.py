#!/usr/bin/env python3
"""Generate native-vector README illustrations (docs/screenshots/v024-*.svg).

Why: the old screenshots embedded PNG/GIF bytes inside SVG <image> tags.
GitHub's SVG sanitizer strips embedded raster data, so they rendered blank,
and the text-only snapshot push channel cannot upload PNG files at all.
These illustrations are drawn with rect/text/path only: no <image>, no
data URIs, no external references, so GitHub renders them as-is and they
push as plain text. Layout/copy follow the real v0.22-v0.24 UI captures
(docs/screenshots/v022-*.png, v224-*.png); all data shown is demo data and
every figure is labelled as a UI illustration, not a screenshot.

Usage: python3 tools/gen_readme_svgs.py   (writes into docs/screenshots/)
"""
import html
import os

OUT = os.path.join(os.path.dirname(__file__), "..", "docs", "screenshots")
FONT = ("-apple-system,'Segoe UI','Noto Sans TC','PingFang TC',"
        "'Microsoft JhengHei',sans-serif")
INK, MUT, FAINT = "#1c1a17", "#6f6a61", "#9a948a"
BG, CARD, LINE, SOFT = "#faf9f6", "#ffffff", "#e4ded2", "#f3f0e9"
VIOLET, ORANGE, TEAL, BLUE, RED = "#6d4aff", "#f06423", "#0e7c6b", "#2563eb", "#d64541"


def esc(s):
    return html.escape(str(s), quote=True)


def T(x, y, s, size=15, weight=400, fill=INK, anchor="start", spacing=None):
    sp = f' letter-spacing="{spacing}"' if spacing else ""
    return (f'<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" '
            f'fill="{fill}" text-anchor="{anchor}"{sp}>{esc(s)}</text>')


def lines(x, y, rows, size=15, weight=400, fill=INK, lh=23, anchor="start"):
    return "".join(T(x, y + i * lh, r, size, weight, fill, anchor)
                   for i, r in enumerate(rows))


def R(x, y, w, h, fill=CARD, stroke=LINE, rx=14, sw=1):
    st = f' stroke="{stroke}" stroke-width="{sw}"' if stroke else ""
    return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{rx}" fill="{fill}"{st}/>'


def pill(x, y, label, fill=CARD, fg=INK, stroke=LINE, size=14, pad=16, h=36):
    w = pad * 2 + sum(size if ord(c) > 0x2E7F else size * 0.58 for c in label)
    return (R(x, y, round(w), h, fill, stroke, h // 2)
            + T(x + w / 2, y + h / 2 + size * 0.36, label, size, 500, fg, "middle")), w


def chip(x, y, label, fill=SOFT, fg=MUT, size=12.5):
    return pill(x, y, label, fill, fg, None, size, 11, 26)


def badge(w, label="UI 示意圖 · v0.24 · 示範資料"):
    p, pw = pill(w - 24, 18, label, "#1c1a17", "#fff", None, 12.5, 13, 28)
    return f'<g transform="translate({-pw},0)">{p}</g>'


def cat(cx, cy, r=17):
    """Simple vector cat avatar (ears + face), no raster."""
    return (
        f'<path d="M{cx-r*0.72} {cy-r*0.35} L{cx-r*0.85} {cy-r*1.05} '
        f'L{cx-r*0.2} {cy-r*0.72} Z" fill="#f2a65a"/>'
        f'<path d="M{cx+r*0.72} {cy-r*0.35} L{cx+r*0.85} {cy-r*1.05} '
        f'L{cx+r*0.2} {cy-r*0.72} Z" fill="#f2a65a"/>'
        f'<circle cx="{cx}" cy="{cy}" r="{r}" fill="#f7c489"/>'
        f'<circle cx="{cx-r*0.36}" cy="{cy-r*0.08}" r="{r*0.11}" fill="{INK}"/>'
        f'<circle cx="{cx+r*0.36}" cy="{cy-r*0.08}" r="{r*0.11}" fill="{INK}"/>'
        f'<path d="M{cx-r*0.22} {cy+r*0.34} Q{cx} {cy+r*0.55} {cx+r*0.22} {cy+r*0.34}" '
        f'stroke="{INK}" stroke-width="1.8" fill="none" stroke-linecap="round"/>')


RAIL = [("Chat", "M12 4a8 8 0 1 0 3.2 15.4L20 21l-1-4.6A8 8 0 0 0 12 4Z"),
        ("搜尋", "M11 5a6 6 0 1 0 0 12 6 6 0 0 0 0-12Zm4.5 10.5L20 20"),
        ("收件匣", "M4 13l2.5-8h11L20 13v6H4v-6Zm0 0h5l1.2 2h3.6L15 13h5"),
        ("Feed", "M5 6h14M5 11h14M5 16h9"),
        ("Ideas", "M9 18h6M10 21h4M12 3a6 6 0 0 1 3.5 10.9c-.7.5-1 1.2-1 2.1h-5c0-.9-.3-1.6-1-2.1A6 6 0 0 1 12 3Z"),
        ("Goals", "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18Zm0 5a4 4 0 1 0 0 8 4 4 0 0 0 0-8Zm0 3.2a.8.8 0 1 0 0 1.6.8.8 0 0 0 0-1.6Z"),
        ("Library", "M6 3h13v18H6zM6 3v18M10 7h5"),
        ("瀏覽器", "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18Zm-9 9h18M12 3c2.5 2.6 3.8 5.7 3.8 9S14.5 18.4 12 21c-2.5-2.6-3.8-5.7-3.8-9S9.5 5.6 12 3Z")]


def rail(active, h=800):
    s = [f'<rect x="0" y="0" width="76" height="{h}" fill="{CARD}"/>',
         f'<line x1="76" y1="0" x2="76" y2="{h}" stroke="{LINE}"/>']
    for i, (label, d) in enumerate(RAIL):
        y = 26 + i * 74
        if label == active:
            s.append(R(10, y - 8, 56, 62, SOFT, None, 14))
        col = INK if label == active else MUT
        s.append(f'<g transform="translate(26,{y}) scale(1.05)"><path d="{d}" '
                 f'fill="none" stroke="{col}" stroke-width="1.7" '
                 f'stroke-linecap="round" stroke-linejoin="round"/></g>')
        s.append(T(38, y + 42, label, 11.5, 600 if label == active else 400, col, "middle"))
        if label == "收件匣":
            s.append(f'<circle cx="52" cy="{y+2}" r="8" fill="{RED}"/>'
                     + T(52, y + 6, "1", 10, 700, "#fff", "middle"))
    s.append(T(38, h - 24, "☰", 17, 400, MUT, "middle"))
    return "".join(s)


def doc(w, h, title, body, defs=""):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" '
            f'viewBox="0 0 {w} {h}" role="img" aria-label="{esc(title)}">'
            f'<title>{esc(title)}</title><defs>{defs}</defs>'
            f'<g font-family="{FONT}"><rect width="{w}" height="{h}" fill="{BG}"/>'
            f'{body}</g></svg>\n')


def settings_nav(active):
    items = ["一般", "瀏覽器", "連接器", "權限", "連線", "分享與範本",
             "資料", "說明與支援", "法務資訊"]
    s = [R(150, 64, 980, 680, CARD, LINE, 20),
         f'<line x1="392" y1="64" x2="392" y2="744" stroke="{LINE}"/>',
         T(184, 122, "設定", 22, 700)]
    for i, it in enumerate(items):
        y = 148 + i * 52
        if it == active:
            s.append(R(172, y - 26, 198, 42, SOFT, None, 11))
        s.append(T(192, y + 2, it, 16.5, 700 if it == active else 400,
                   INK if it == active else MUT))
    s.append(T(192, 712, "✕  關閉", 15, 400, MUT))
    return "".join(s)


# ---------------------------------------------------------------- scenes
def scene_project_board():
    s = [rail("Library")]
    s.append(T(104, 58, "Library", 27, 700))
    s.append(lines(104, 86, ["喵斯為你做的 Spaces、文件", "與檔案都在這裡。"], 13.5, 400, MUT, 20))
    nav = [("全部", "2"), ("已釘選", "0"), ("Spaces", "2"), ("文件", "0"),
           ("資料庫", "0"), ("圖片", "0"), ("影片", "0"), ("回收桶", "0")]
    for i, (label, n) in enumerate(nav):
        y = 152 + i * 46
        if label == "Spaces":
            s.append(R(96, y - 24, 196, 38, SOFT, None, 10))
        s.append(T(116, y + 2, label, 15.5, 700 if label == "Spaces" else 400,
                   INK if label == "Spaces" else MUT))
        s.append(T(274, y + 2, n, 13, 400, FAINT, "end"))
    # main board
    s.append(R(316, 40, 928, 720, CARD, LINE, 18))
    p, _ = pill(340, 60, "‹  Spaces", CARD, MUT)
    s.append(p + T(468, 86, "project-board.html", 21, 700))
    p, _ = pill(700, 64, "Space", SOFT, MUT, None, 12.5, 11, 26)
    s.append(p)
    for i, b in enumerate(["開啟", "在對話中討論", "釘選", "分享 Space", "下載"]):
        p, _ = pill(340 + i * 158, 112, b, CARD, INK, LINE, 13.5, 14, 34)
        s.append(p)
    s.append(f'<rect x="340" y="162" width="880" height="150" rx="16" fill="url(#g1)"/>')
    s.append(T(372, 198, "PROJECT BOARD", 13, 700, VIOLET, spacing="2.5"))
    s.append(T(372, 238, "專案看板", 34, 800))
    s.append(T(372, 272, "把事情推過終點線 — 拖曳卡片，或用按鈕移欄。", 15, 400, MUT))
    p, _ = pill(880, 238, "＋ 新增卡片", VIOLET, "#fff", None, 15, 18, 42)
    s.append(p)
    s.append(R(372, 330, 816, 74, CARD, LINE, 14))
    s.append(T(396, 360, "整體進度", 13.5, 600, MUT))
    s.append(T(620, 360, "25% · 已完成 2 / 8 張卡片", 14.5, 700))
    s.append(R(396, 374, 300, 10, SOFT, None, 5))
    s.append(R(396, 374, 75, 10, VIOLET, None, 5))
    p, _ = pill(880, 348, "搜尋卡片、負責人、標籤", CARD, FAINT, LINE, 13.5, 16, 38)
    s.append(p)
    cols = [("待處理", VIOLET, [("整理使用者訪談結論", "研究", "小庭", "高優先", "12/25 到期"),
                               ("補齊錯誤訊息文案", "文件", "阿哲", "中優先", "12/27 到期")]),
            ("進行中", ORANGE, [("首頁主視覺改版", "設計", "阿哲", "高優先", "明天到期"),
                               ("匯出流程加上預覽", "前端", "小庭", "中優先", "12/26 到期")]),
            ("待確認", TEAL, [("晨報範本上線檢查", "範本", "小庭", "中優先", "今天到期"),
                             ("連線邀請文案複審", "文件", "阿哲", "低優先", "12/28 到期")])]
    for ci, (name, col, cards) in enumerate(cols):
        x = 340 + ci * 300
        s.append(R(x, 424, 280, 296, SOFT, None, 16))
        s.append(f'<circle cx="{x+26}" cy="452" r="6" fill="{col}"/>')
        s.append(T(x + 42, 459, name, 17, 700))
        s.append(T(x + 252, 459, "＋", 18, 400, MUT, "middle"))
        for ri, (t1, tag, who, pri, due) in enumerate(cards):
            y = 474 + ri * 122
            s.append(R(x + 14, y, 252, 110, CARD, LINE, 13))
            c, _ = chip(x + 28, y + 14, tag, "#efeaff", VIOLET)
            s.append(c)
            s.append(T(x + 28, y + 66, t1, 16.5, 700))
            s.append(f'<circle cx="{x+40}" cy="{y+90}" r="11" fill="{col}"/>'
                     + T(x + 40, y + 95, who[1], 11, 700, "#fff", "middle"))
            s.append(T(x + 58, y + 95, who, 13, 400, MUT))
            s.append(T(x + 238, y + 95, due, 12.5, 600,
                       RED if pri == "高優先" else MUT, "end"))
    s.append(T(340, 748, "Space · 狀態自動保存（本地資料庫）", 13, 400, FAINT))
    s.append(badge(1280))
    defs = ('<linearGradient id="g1" x1="0" y1="0" x2="1" y2="1">'
            '<stop offset="0" stop-color="#e9e2ff"/><stop offset="0.55" stop-color="#fdeee4"/>'
            '<stop offset="1" stop-color="#e2f2ee"/></linearGradient>')
    return doc(1280, 800, "Meowse 專案看板範本（UI 示意圖）", "".join(s), defs)


def _template_card(x, y, w, title, desc, tags, color, btn):
    s = [R(x, y, w, 168, CARD, LINE, 15),
         f'<rect x="{x}" y="{y}" width="{w}" height="5" rx="2.5" fill="{color}"/>',
         T(x + 24, y + 44, title, 19, 700),
         T(x + 24, y + 76, desc, 14.5, 400, MUT)]
    cx = x + 24
    for t in tags:
        c, cw = chip(cx, y + 92, t)
        s.append(c)
        cx += cw + 8
    p, _ = pill(x + 24, y + 124, btn, INK, "#fff", None, 14, 18, 36)
    s.append(p)
    return "".join(s)


def scene_share_templates():
    s = [rail("Chat"), settings_nav("分享與範本")]
    s.append(T(428, 122, "分享與範本", 24, 700))
    s.append(T(428, 152, "範本一鍵建立；分享包匯出前自動掃描攔截密鑰、匯入先預覽確認。", 14.5, 400, MUT))
    s.append(T(428, 178, "認證只存加密憑證庫，永遠不進分享包。", 14.5, 400, MUT))
    s.append(T(428, 216, "Space 範本藝廊（6 個）", 17, 700))
    cards = [("專案看板", "把事情推過終點線", ["四欄拖曳", "負責人/標籤篩選", "進度條"], VIOLET),
             ("會議紀錄", "議程、決策與待辦，一場會議一頁講清楚", ["決策/待辦萃取", "議程清單"], TEAL),
             ("每日簡報", "先看今天最重要的一件事，再開始", ["今日焦點", "行程時間軸"], ORANGE),
             ("待辦追蹤", "先處理逾期的，再專心今天的", ["逾期/今天分組", "快速新增"], VIOLET),
             ("習慣花園", "每天澆一點水，習慣就會自己長大", ["打卡與連續天數"], TEAL),
             ("閱讀書架", "想讀的、正在讀的、讀完的，都在這面牆上", ["閱讀進度", "心得卡"], ORANGE)]
    # two visible rows + hint of third, like the real scrollable gallery
    for i, (t1, d, tags, col) in enumerate(cards[:4]):
        s.append(_template_card(428 + (i % 2) * 344, 234 + (i // 2) * 184,
                                328, t1, d, tags, col, "一鍵建立"))
    s.append(T(428, 726, "還有習慣花園、閱讀書架；建立後也能在對話裡請喵斯改標題、顏色或內容。",
               13.5, 400, FAINT))
    s.append(badge(1280))
    return doc(1280, 800, "Meowse 分享與範本（UI 示意圖）", "".join(s))


def scene_bot_templates():
    s = [rail("Chat"), settings_nav("分享與範本")]
    s.append(T(428, 122, "Bot／助理範本", 24, 700))
    s.append(T(428, 152, "一鍵套用整隻助理：人設＋技能＋排程一起到位，套用後就是你的。", 14.5, 400, MUT))
    cards = [("晨報主編", "每天早上把世界整理成一頁給你",
              ["1 技能 · 1 排程", "「給我今天的晨報」"], ORANGE),
             ("會議祕書", "開完會，決策與待辦自動整理好",
              ["1 技能 · 1 排程", "「整理會議筆記」"], TEAL),
             ("專案推進者", "盯進度、抓逾期、推下一步",
              ["1 技能 · 2 排程", "「專案卡在哪？」"], VIOLET),
             ("研究助理", "查證優先，結論附來源",
              ["1 技能 · 1 排程", "「研究並給結論」"], BLUE)]
    for i, (t1, d, tags, col) in enumerate(cards):
        s.append(_template_card(428 + (i % 2) * 344, 182 + (i // 2) * 184,
                                328, t1, d, tags, col, "套用這個助理"))
    s.append(R(428, 566, 672, 110, SOFT, None, 15))
    s.append(T(452, 606, "匯出我的 Bot 範本", 17, 700))
    s.append(lines(452, 634, ["人設＋技能＋排程打包；不含密鑰、記憶、對話與個人資料，",
                              "匯出前先掃描，同事匯入先預覽確認。"], 13.5, 400, MUT, 21))
    p, _ = pill(884, 606, "匯出", CARD, INK)
    s.append(p)
    p, _ = pill(968, 606, "匯入 Bot 包", CARD, INK)
    s.append(p)
    s.append(T(428, 716, "排程範本也在這裡：每日晨報、主動巡視、每週回顧，一鍵啟用。",
               13.5, 400, FAINT))
    s.append(badge(1280))
    return doc(1280, 800, "Meowse Bot 範本（UI 示意圖）", "".join(s))


def scene_feed():
    s = [rail("Feed")]
    x, w = 150, 980
    s.append(T(x, 76, "Feed", 32, 800))
    s.append(T(x, 108, "喵斯依你的需求在背景寫的短帖。新帖靜靜出現，不打擾聊天。",
               15, 400, MUT))
    s.append(R(x, 132, w, 118, CARD, LINE, 16))
    s.append(T(x + 26, 166, "你的需求", 14, 700, BLUE))
    s.append(T(x + 26, 196, "寫下你想看什麼（主題、來源、語氣），喵斯就會照著寫。",
               15, 400, MUT))
    p, _ = pill(x + 26, 210 - 2, "編輯", CARD, INK, LINE, 14, 18, 34)
    s.append(p)
    p, _ = pill(x + 116, 208, "產生", INK, "#fff", None, 14, 18, 34)
    s.append(p)
    p, _ = pill(x + w - 250, 206, "搜尋過去帖子", CARD, FAINT, LINE, 13.5, 16, 38)
    s.append(p)
    posts = [("入門", "歡迎來到 Meowse",
              ["這是你的 Feed：喵斯依你的 brief 在背景寫的短帖。",
               "點上方「編輯」寫下你想看什麼，再按「產生」立即來一則。"],
              "今天 上午07:13 · 新用戶入門帖"),
             ("入門", "五個分頁",
              ["Chat 聊天、Feed 短帖、Ideas 建議卡、Goals 目標、",
               "Library 成果與檔案。點聊天上方頭像看活動與核准。"],
              "今天 上午07:13 · 新用戶入門帖"),
             ("入門", "記憶與排程",
              ["重要事寫進 MEMORY.md；排程在活動的「即將到來」管理，",
               "結果會回到對話或收件匣，不用盯著畫面等。"],
              "今天 上午07:13 · 新用戶入門帖")]
    for i, (kicker, title, body, meta) in enumerate(posts):
        y = 274 + i * 176
        s.append(R(x, y, w, 158, CARD, LINE, 16))
        s.append(T(x + 26, y + 38, kicker, 13.5, 700, BLUE))
        s.append(T(x + 26, y + 72, title, 23, 800))
        s.append(lines(x + 26, y + 100, body, 15, 400, INK, 23))
        s.append(T(x + 26, y + 142, meta, 12.5, 400, FAINT))
        for j, act in enumerate(["♡ 喜歡", "討論", "為什麼"]):
            s.append(T(x + w - 300 + j * 92, y + 142, act, 13.5, 400, MUT))
        s.append(T(x + w - 26, y + 142, "刪除", 13.5, 400, MUT, "end"))
    s.append(badge(1280))
    return doc(1280, 800, "Meowse Feed（UI 示意圖）", "".join(s))


def scene_network():
    s = [rail("Chat"), settings_nav("連線")]
    s.append(T(428, 122, "助理連線", 24, 700))
    s.append(lines(428, 152, ["本地優先直連（同區網／VPN 或可達位址），無雲端 relay；",
                              "對方離線或位址不可達時訊息送不到，不假裝跟雲端相同。"],
                   14.5, 400, MUT, 22))
    s.append(R(428, 206, 672, 330, CARD, LINE, 16))
    s.append(T(456, 244, "連線是什麼？", 17.5, 700))
    s.append(lines(456, 274, ["把你的助理和同事的助理連起來，之後協調事情不用你自己傳話：",
                              "在對話裡交代一句，你的助理就會去問對方的助理。",
                              "分享任何東西出去之前，預設會先跳確認卡問你，你按了才會送。"],
                   14.5, 400, INK, 23))
    steps = [("先確認兩台電腦連得到彼此", "同一個公司區網或 VPN 就可以，不用經過雲端。兩邊的 Meowse 都要開著。"),
             ("一方產生邀請碼", "填好名字與區網位址，按「建立邀請碼」傳給對方（24 小時內有效、只能用一次）。"),
             ("對方貼上邀請碼接受", "對方在自己的「設定＞連線」貼上邀請碼、按「接受並連線」，兩邊就連好了。")]
    for i, (t1, d) in enumerate(steps):
        y = 372 + i * 56
        s.append(f'<circle cx="472" cy="{y-6}" r="13" fill="#e6eeff"/>'
                 + T(472, y - 1, str(i + 1), 13, 700, BLUE, "middle"))
        s.append(T(498, y, t1, 15.5, 700))
        s.append(T(498, y + 24, d, 13, 400, MUT))
    s.append(R(428, 556, 672, 128, SOFT, None, 16))
    s.append(cat(468, 600, 18))
    s.append(T(498, 594, "喵斯", 16.5, 700))
    s.append(T(552, 594, "你的助理", 13.5, 400, MUT))
    s.append(T(498, 624, "分享規則：先問我（預設）— 任何分享先經你確認才送出。", 14, 400, MUT))
    # toggle on
    s.append(R(1004, 584, 64, 34, TEAL, None, 17))
    s.append('<circle cx="1051" cy="601" r="13" fill="#ffffff"/>')
    p, _ = pill(456, 640, "建立邀請碼", INK, "#fff", None, 14, 18, 36)
    s.append(p)
    p, _ = pill(606, 640, "貼上邀請碼接受", CARD, INK, LINE, 14, 18, 36)
    s.append(p)
    s.append(badge(1280))
    return doc(1280, 800, "Meowse 助理連線（UI 示意圖）", "".join(s))


def scene_library_mobile():
    w, h = 420, 840
    s = [T(28, 52, "☰", 20, 400, MUT)]
    x = 20
    for label, on in [("全部  1", True), ("已釘選  0", False), ("Spaces  1", False)]:
        p, pw = pill(x, 72, label, SOFT if on else CARD, INK if on else MUT,
                     BLUE if on else LINE, 14, 16, 40)
        s.append(p)
        x += pw + 10
    p, _ = pill(20, 132, "‹ 全部", CARD, MUT, LINE, 14, 14, 38)
    s.append(p)
    s.append(T(124, 158, "expense-tracker.html", 19, 700))
    s.append(T(w - 28, 158, "✕", 17, 400, MUT, "end"))
    x = 20
    for b in ["開啟", "在對話中討論", "釘選", "重新命名"]:
        p, pw = pill(x, 186, b, CARD, INK, LINE, 13.5, 14, 36)
        s.append(p)
        x += pw + 9
    s.append(R(20, 240, w - 40, 442, CARD, LINE, 18))
    s.append(T(44, 292, "記帳範例", 26, 800))
    s.append(lines(44, 324, ["Space 資料層範例：資料存在這個 Space 專屬的",
                             "本地 SQLite，agent 也能讀寫同一份資料。"],
                   13.5, 400, MUT, 21))
    s.append(R(44, 382, w - 88, 92, CARD, LINE, 14))
    s.append(T(66, 428, "NT$ 150", 27, 800))
    s.append(T(66, 456, "共 2 筆", 13.5, 400, MUT))
    s.append(R(44, 492, 220, 46, CARD, LINE, 11))
    s.append(T(62, 521, "項目（如 午餐）", 14.5, 400, FAINT))
    s.append(R(44, 552, 150, 46, CARD, LINE, 11))
    s.append(T(62, 581, "金額", 14.5, 400, FAINT))
    s.append(R(208, 552, 150, 46, CARD, LINE, 11))
    s.append(T(226, 581, "分類", 14.5, 400, FAINT))
    p, _ = pill(44, 614, "新增", INK, "#fff", None, 15, 24, 44)
    s.append(p)
    s.append(R(20, 694, w - 40, 1, LINE, None, 0))
    rows = [("範例：捷運", "交通", "30"), ("範例：午餐", "餐飲", "120")]
    s.append(T(44, 724, "項目", 14, 700) + T(216, 724, "分類", 14, 700)
             + T(292, 724, "金額", 14, 700))
    for i, (a, b, c) in enumerate(rows):
        y = 756 + i * 0  # single row visible above tab bar, like real capture
        if i == 0:
            s.append(T(44, y, a, 14.5, 400) + T(216, y, b, 14.5, 400)
                     + T(292, y, c, 14.5, 400))
            p, _ = pill(332, y - 22, "刪除", SOFT, MUT, None, 12.5, 12, 30)
            s.append(p)
    # bottom tab bar (5 tabs + more)
    s.append(f'<rect x="0" y="{h-64}" width="{w}" height="64" fill="{CARD}"/>'
             f'<line x1="0" y1="{h-64}" x2="{w}" y2="{h-64}" stroke="{LINE}"/>')
    tabs = ["Chat", "Feed", "Ideas", "Goals", "Library", "更多"]
    for i, t1 in enumerate(tabs):
        cx = 38 + i * 69
        if t1 == "Library":
            s.append(R(cx - 30, h - 58, 60, 52, SOFT, None, 13))
        s.append(T(cx, h - 34, "▢" if t1 == "Library" else "○", 15, 400,
                   INK if t1 == "Library" else MUT, "middle"))
        s.append(T(cx, h - 13, t1, 11.5, 700 if t1 == "Library" else 400,
                   INK if t1 == "Library" else MUT, "middle"))
    s.append(badge(w, "UI 示意圖 · v0.24"))
    return doc(w, h, "Meowse 手機版 Library（UI 示意圖）", "".join(s))


def scene_demo_flow():
    w, h = 1280, 720
    s = [cat(72, 66, 26), T(116, 62, "Meowse 30 秒 Demo", 30, 800),
         T(116, 94, "開始聊天 → 結果優先對話 → 換 Avatar → 一鍵建專案看板 → 助理連線邀請碼 → 每日晨報排程",
           15, 400, MUT)]
    steps = [("開始聊天", ["打開就是對話，", "不用先學設定。"], VIOLET),
             ("結果優先", ["工具步驟摺疊成一行進度，", "完成直接給結果；需要你", "決策時才跳確認卡。"], ORANGE),
             ("換 Avatar", ["助理有自己的頭像與動畫，", "處理中、完成都看得出來。"], TEAL),
             ("一鍵建專案看板", ["Space 範本一鍵建立，", "拖曳卡片、篩選負責人，", "進度一目了然。"], VIOLET),
             ("助理連線邀請碼", ["本地直連、無雲端 relay；", "分享預設「先問我」，", "你按了才會送。"], BLUE),
             ("每日晨報排程", ["排程範本一鍵啟用，", "結果回到對話或收件匣，", "不用盯著畫面等。"], ORANGE)]
    for i, (t1, body, col) in enumerate(steps):
        x = 56 + (i % 3) * 404
        y = 140 + (i // 3) * 216
        s.append(R(x, y, 368, 184, CARD, LINE, 18))
        s.append(f'<circle cx="{x+40}" cy="{y+44}" r="19" fill="{col}"/>'
                 + T(x + 40, y + 51, str(i + 1), 17, 800, "#fff", "middle"))
        s.append(T(x + 72, y + 53, t1, 20, 800))
        s.append(lines(x + 28, y + 96, body, 15, 400, MUT, 25))
        if i % 3 != 2:
            s.append(T(x + 386, y + 100, "→", 26, 700, FAINT, "middle"))
    s.append(R(56, 592, 1168, 76, INK, None, 16))
    s.append(T(88, 638, "本地優先：對話與檔案預設只存你的電腦 · 模型可換（讀你 Pi 的既有設定）· 範本可分享給同事",
               16.5, 600, "#fff"))
    s.append(badge(w, "流程示意圖 · v0.24 · 示範資料"))
    return doc(w, h, "Meowse 30 秒 Demo 流程（示意圖）", "".join(s))


SCENES = {
    "v024-00-demo-flow.svg": scene_demo_flow,
    "v024-01-project-board.svg": scene_project_board,
    "v024-02-share-templates.svg": scene_share_templates,
    "v024-03-bot-templates.svg": scene_bot_templates,
    "v024-04-feed.svg": scene_feed,
    "v024-05-network.svg": scene_network,
    "v024-06-library-mobile.svg": scene_library_mobile,
}


def main():
    os.makedirs(OUT, exist_ok=True)
    for name, fn in SCENES.items():
        svg = fn()
        assert "<image" not in svg and "data:" not in svg and "href" not in svg, name
        path = os.path.join(OUT, name)
        with open(path, "w", encoding="utf-8") as f:
            f.write(svg)
        print(f"{name}: {len(svg.encode('utf-8'))} bytes")


if __name__ == "__main__":
    main()
