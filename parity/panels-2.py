"""Take panel pictures in two paused, plain USA saves. Only run 'play' under a game ticket.

    python parity/panels-2.py check --game GAME --saves SAVES --sample BEGUN.png
    python tools/blood.py ticket game --why "USA panel pictures" -- python parity/panels-2.py play \\
        --game GAME --saves SAVES --bin BIN --profiles PROFILES --out OUT

GAME is the test copy of hoi4.exe. BIN holds Z4's clock-capable battleplan-cli.exe.
Add --follow-up and use Z4/bin_today for BIN to record the missing player pictures.
This runs the two saves in turn, answering an event in each. Only on the private
1936 copy, a console war with Liberia asks the game to open a peace conference.
PROFILES is a separate, hyphen-free scratch path. Each launch has a fresh profile.
Uses Z4's settings at 1280x720, smoke's outer-window pixels and the installed button
art. Clicks and wheels can briefly take focus. Read result.txt with the PNGs.
A picture is a request for visual inspection, not a verdict about what opened.
"""
import argparse
import ctypes
from ctypes import wintypes
from pathlib import Path
import subprocess
import sys
import time

import cv2
import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent / "Z4"))
import game
from play_on import head_of
from whole_game import Whole

SAVES = ("plain_USA_1.hoi4", "plain_USA_1942_06_15.hoi4")
SIZE = (1280, 720)
# countryproductionlineview.gfx and topbar.gfx. Each strip contains several frames.
LINES = {"tank": "armour", "plane": "aircraft", "ship": "naval", "gun": "inf_art"}
# Each of the four line buttons in its own part of the row: their artwork is alike enough to be mistaken for its neighbour.
LINE_BOXES = {"gun": (15, 235, 105, 295), "tank": (95, 235, 185, 295), "plane": (175, 235, 268, 295), "ship": (340, 235, 432, 295)}
TOP = {"officer-corps": "staff_office", "intelligence": "intelligence", "research": "science"}
TOOLBAR = (90, 30, 710, 80)
NEWS_TITLE = (280, 0, 1000, 215)
CONFERENCE = (280, 0, 1000, 110)
EVENT_REPLY = (550, 240, 660, 645)
NEWS_REPLY = (415, 340, 528, 719)
SHERMAN = (925, 360, 1025, 440)


def buttons(root):
    def strip(name, count):
        with Image.open(root / "gfx/interface" / (name + ".dds")) as art:
            width = art.width // count
            return [art.crop((i * width, 0, (i + 1) * width, art.height)).convert("RGBA") for i in range(count)]

    return {
        **{key: strip("add_prod_" + name + "_line", 3) for key, name in LINES.items()},
        **{key: strip("topbar/toolbar/" + name + "_button", 2) for key, name in TOP.items()},
        "variant": strip("create_variants_button", 5),
        "increase": strip("naval_increase_amount", 1),
        # The name covers the middle of the option. Match only its unlettered left end.
        "option": [frame.crop((0, 0, 48, frame.height)) for frame in strip("event_option_entry", 1)],
        "masthead": [strip("event_news_bg", 1)[0].crop((95, 17, 405, 65))],
        "victory": [strip("peace_conference/top_art_winning_conference", 1)[0].crop((112, 8, 470, 78))],
        "equipment": strip("equip_overview_button", 1),
        "headquarters": strip("officer_corp/army_hq_button", 1),
        "close": strip("closebutton", 1),
    }


def locate(image, frames, box):
    """Match inside the control's GUI area. For variant buttons take the first complete row."""
    area = np.asarray(image.crop(box).convert("RGB"))
    points = []
    for frame in frames:
        # Use the inner artwork to avoid transparent edges and unrelated backgrounds.
        w, h = frame.size
        tile = np.asarray(frame.convert("RGB"))[4:h-4, 4:w-4]
        scores = cv2.matchTemplate(area, tile, cv2.TM_CCOEFF_NORMED)
        score = scores.max()
        if score >= 0.65:
            # The same frame may occur several times, with slightly different brightness.
            candidates = np.argwhere(scores >= max(0.65, score - 0.06))
            y, x = min(candidates, key=lambda p: (p[0] // 8, -scores[tuple(p)]))
            points.append((int(y) + h // 2 - 4 + box[1], int(x) + w // 2 - 4 + box[0], scores[y, x]))
    if not points:
        return None
    y, x, _ = min(points, key=lambda p: (p[0] // 8, -p[2]))
    return x, y


def classic(run):
    # equipmentupgradedesignerwindow.gui puts this X at (1009,135). The
    # underlying production list has a different X at (1000,99).
    close = run.find("close", (977, 115, 1040, 164))
    if not close:
        return
    left, top = close[0] - 519, close[1] - 25
    run.move(left + 464, top + 378)
    run.shot("gun-save", "Classic Save caption, XP and reason for disabling")
    run.click(left + 96, top + 376)
    run.shot("organisations", "Design team list, size, bonuses and availability")
    # industrial_organization_list.gui, position_equipment_designer. Its
    # window can be moved up to fit the 720-pixel client.
    roster = run.find("close", (750, 40, 835, 130))
    if roster:
        x, y = roster
        # The first organisation's Details button; its art is drawn over by its caption.
        run.click(x - 72, y + 239)
        run.await_close((1190, 0, 1280, 60))
        run.shot("organisation", "Organisation size, progress bar, policy and unlocked traits")
        detail = run.find("close", (1190, 0, 1280, 60))
        if not detail:
            return
        run.move(detail[0] - 1080, detail[1] + 93)
        run.shot("funds", "Actual funds, effective threshold, gain and modifiers")
        run.click(detail[0] - 333, detail[1] + 14)
        run.shot("organisation-history", "Past projects, designs and dates")
        run.click(*detail)
        run.shot("team-return", "Design team list after inspecting the organisation")
        roster = run.find("close", (750, 40, 835, 130))
        if roster:
            run.click(*roster)
    run.shot("upgrades", "Available classic upgrades and their current levels")
    if not run.find("close", (977, 115, 1040, 164)):
        return
    if run.button("increase", (left, top + 85, left + 530, top + 332)):
        run.shot("upgrade", "One increase, changed values, XP, enabled Save or refusal")
    run.click(*close)


def designer(run, name, war=False):
    # The production list opens on the right. The left icon belongs to the industrial
    # organisation. The variant button is near the far right in both entry templates.
    if not run.button(name, LINE_BOXES[name]):
        return
    run.shot(name + "-list", "Available patterns, current and obsolete flags, variant and organisation icons")
    # The 1942 list starts with the classic Sherman T1E3. The third row is the M4 Sherman.
    box = (925, 400 if name == "ship" else 175, 1025, 695)
    if not run.button("variant", SHERMAN if war and name == "tank" else box):
        return
    run.await_close((977, 115, 1040, 164) if name == "gun" else (1110, 65, 1210, 155))
    run.shot(name, "Selected design, slot pictures, roles, costs, all three columns and Save caption")
    # Locate the editor before sending any input relative to it. Its close button is
    # 32 x 33, offset from the top right in each of the four GUI files.
    if name == "gun":
        classic(run)
        return
    close = run.find("close", (1110, 65, 1210, 155))
    if not close:
        return
    width = 1097 if name == "ship" else 1091
    left, top = close[0] - width + 28, close[1] - 22
    run.move(left + 466, top + 520)
    run.shot(name + "-save", "Enabled state, XP cost, duplication and unmet prerequisites")
    run.move(left + 650, top + 80)
    run.shot(name + "-speed", "Displayed speed, breakdown, units and colour of first value")
    # equipment_modules at (13,146), slot zero is on the lower row on ships.
    run.click(left + 51, top + (469 if name == "ship" else 170))
    run.shot(name + "-slot", "First slot, categories, incompatible and locked modules")
    run.wheel(left + 268, top + 327)
    run.shot(name + "-scroll", "Last visible module, scroll thumb and clipping, or a list that fits")
    run.click(*close)


def tour(run, war):
    run.shot("map", "Save, date, country, alerts and top bar before opening any panel")
    run.key("Y")
    run.shot("production", "Factories, dockyards, line order, output, efficiency and resources")
    for name in LINES:
        designer(run, name, war)
        run.shot(name + "-return", "Production controls after closing the design or an unavailable variant")
    run.key("U")
    run.shot("deployment", "Recruitment queue and first available division template")
    run.click(813, 276)
    run.await_close((1170, 0, 1250, 59))
    run.shot("division", "Template, supports, regiment grid, equipment, headline figures and colours")
    close = run.find("close", (1170, 0, 1250, 59))
    if close:
        run.click(127, 310)
        run.shot("battalion", "First regiment, replacement choices, disabled rows, XP cost")
        run.wheel(375, 350)
        run.shot("battalion-scroll", "Last replacement choices and clipping")
        run.click(*close)
    for key, name, purpose in [
        ("O", "army", "Divisions, manpower, equipment and commanders"),
        ("P", "fleet", "Ships, task forces, command and strength"),
        ("L", "air", "Air wings, missions, strength and equipment"),
        ("R", "trade", "Resources, imports, exports and civilian factory costs"),
        ("T", "construction", "Queues, repairs, allocation and completion dates"),
        ("I", "logistics", "Stock, deficit and production by equipment"),
        ("E", "market", "Equipment market: contracts, access and stock for sale"),
        ("Q", "politics", "Power, ruling party, spirits, focus, stability and war support"),
    ]:
        run.key(key)
        run.shot(name, purpose)
        if name == "market":
            run.click(248, 686)
            run.shot("diplomacy", "Relations, wars, pacts and country list")
        if name == "army" and run.button("equipment", (430, 78, 500, 140)):
            run.shot("army-details", "Equipment counts, deployed manpower and reinforcement needs")
    run.click(85, 482)
    run.shot("occupation", "Occupied territories, garrisons, compliance or disabled control")
    for name, purpose in [
        ("officer-corps", "Advisors, military command, spirits and doctrine controls"),
        ("intelligence", "Agency creation or upgrades, operatives and available operations"),
        ("research", "Research slots, costs and organisations"),
    ]:
        if run.button(name, TOOLBAR):
            run.shot(name, purpose)
            if name == "officer-corps":
                run.click(105, 221)
                run.shot("headquarters", "Available HQ templates, costs, deployed and captured counts")
            if name == "research":
                run.click(388, 130)
                run.shot("projects", "Facilities, scientists and available special projects")
    run.click(110, 55)
    run.shot("faction", "Membership, faction goals or creation state")
    run.key("Q")
    run.shot("country", "Active national focus or empty selection before opening the tree")
    run.click(306, 148)
    run.shot("focus", "Focus tree, available and locked branches and active progress")
    run.key("ESC")
    run.click(602, 368)
    run.shot("state", "State buildings, province, supply, ownership and intel at the saved camera")
    run.misses("A peace conference requires a save with an active conference")
    # Last, so no popup can intercept another panel's clicks. Leave the choice unanswered.
    run.event("news.1" if war else "usa.1")
    run.shot("news" if war else "event", "Game-generated choices, picture, wrapping, option positions and paper height")


def offer(run, war):
    name, key = ("news", "news.1") if war else ("event", "usa.1")
    run.event(key)
    run.shot(name, "Offered options, art, text wrapping and window height")
    # EventWindow_News and EventWindow have different left margins. Their bottom
    # sections follow the description, so find the button after the text has wrapped.
    box = NEWS_REPLY if war else EVENT_REPLY
    if war and not run.find("masthead", NEWS_TITLE):
        return
    if not run.find("option", box):
        return
    # Give the recorder one whole hour with the offer outstanding. Locate the
    # option again in case another popup came to the front at the hour boundary.
    run.advance()
    run.shot(name + "-held", "Offer still visible one hour later")
    if war and not run.find("masthead", NEWS_TITLE):
        return
    option = run.find("option", box)
    if not option:
        return
    x, y = option
    run.move(x + 150, y)
    run.shot(name + "-hover", "First option and the consequences the game lists")
    run.click(x + 150, y)
    run.move(650, 100)
    run.shot(name + "-reply", "Window after taking the first reply")
    run.check_reply(box)


def follow_up(run, war):
    run.shot("player", "USA controls the country at the start of the recording")
    run.key("I")
    run.shot("stockpiles", "Player needs, daily balance, stocks, deficits and surplus equipment")
    run.scroll_stocks()
    run.key("Y")
    run.shot("production", "Player production before opening the design")
    designer(run, "tank" if war else "gun", war)
    run.shot("production-return", "Production after the designer closes")
    run.key("ESC")
    run.advance()
    offer(run, war)
    run.advance()
    run.shot("after", "First hour after the reply, including political power and alerts")
    run.advance()  # Finish sampling the hour shown in after.png.
    if not war:
        # Liberia has only state 298. Monrovia (7959) is its sole victory point.
        # Hand over control, not ownership. Annexation would skip the conference.
        run.console("eval_effect declare_war_on = { target = LIB type = annex_everything }")
        run.console("setcontroller USA 7959")
        run.console("setcontroller USA 8006")
        run.shot("war", "War and control changes before the surrender check")
        run.conference()


def window_box(window):
    user = ctypes.windll.user32
    outer, client, corner = wintypes.RECT(), wintypes.RECT(), wintypes.POINT()
    hwnd = wintypes.HWND(window)
    if not (user.GetWindowRect(hwnd, ctypes.byref(outer)) and user.GetClientRect(hwnd, ctypes.byref(client))
            and user.ClientToScreen(hwnd, ctypes.byref(corner))):
        raise game.Stop("The game's client area could not be located")
    x, y = corner.x - outer.left, corner.y - outer.top
    if abs(client.right * SIZE[1] - client.bottom * SIZE[0]) > max(SIZE):
        raise game.Stop(f"Expected a 1280x720 game window, got {client.right}x{client.bottom}")
    return x, y, x + client.right, y + client.bottom


def outer_point(box, x, y):
    if not (0 <= x < SIZE[0] and 0 <= y < SIZE[1]):
        raise game.Stop(f"Point outside client area: {x}, {y}")
    left, top, right, bottom = box
    return left + round(x * (right - left) / SIZE[0]), top + round(y * (bottom - top) / SIZE[1])


class Panels(Whole):
    def programs(self, flavour):
        return self.asked.bin

    def stage(self):
        super().stage()
        # Z4 normally suppresses newspapers. Change only this launch's private profile.
        settings = self.profile / "settings.txt"
        settings.write_bytes(settings.read_bytes().replace(b"popup_news=no", b"popup_news=yes"))

    def advance(self):
        self.ready()
        self.play(1)
        self.saved_hour += 1
        self.ready()

    def scroll_stocks(self):
        # Only the left-hand names and icons move here. Exclude tooltips, the
        # animated map and resource numbers. Stop when the list stops moving.
        def rows():
            return np.asarray(self.image.crop((10, 200, 135, 476)).convert("L"), dtype=np.int16)

        previous = rows()
        page = 1
        while True:
            self.wheel(300, 360)
            self.move(650, 100)
            self.shot(f"stockpiles-{page}", "Next player equipment rows and the scroll thumb")
            current = rows()
            if (np.abs(current - previous) > 24).mean() < 0.004:
                return
            previous = current
            page += 1

    def conference(self):
        # A player conference stops the clock. Leave it open for a fresh paused
        # sample. The first midnight after the declaration decides capitulation.
        start = self.saved_hour
        self.pause(False)
        self.wait(lambda: self.present()["paused"] or self.hour() >= start + game.DAY,
                  180, "a conference pauses the game or a full day passes")
        self.pause(True)
        self.saved_hour = self.present()["hour"]
        self.shot("peace", "Inspect for the conference, victors, demands, turn and available score")
        self.find("victory", CONFERENCE)

    def check_reply(self, box):
        if locate(self.image, self.art["option"], box):
            self.misses(f"{self.doing}: a reply button is still visible")

    def ready(self):
        self.look_at_game(self.doing)
        now = self.present()
        if not now["paused"] or now["hour"] != self.saved_hour:
            raise game.Stop("The game left the requested paused hour")

    def look(self, name):
        path = self.picture(name)
        with Image.open(path) as picture:
            self.image = picture.crop(window_box(self.game.window)).convert("RGB").resize(SIZE)
        return path

    def await_close(self, box):
        """A designer needs seconds to come up on a busy computer. Look until its close button stands; what never comes is told by the shot behind it."""
        for turn in range(24):
            time.sleep(0.6)
            path = self.look(f"wait-{self.doing}-{turn}")
            path.unlink()
            if locate(self.image, self.art["close"], box):
                return True
        self.say(f"{self.doing}: no window stood after fifteen seconds")
        return False

    def shot(self, name, purpose):
        """Taken once two looks behind each other show the same, five seconds at most: a window that is still coming is no picture."""
        self.doing = name
        self.ready()
        time.sleep(0.85)
        before = None
        for turn in range(8):
            path = self.look(f"wait-{name}-{turn}")
            path.unlink()
            now = np.asarray(self.image.convert("L").resize((320, 180)), dtype=np.int16)
            if before is not None and (np.abs(now - before) > 24).mean() < 0.004:
                break
            before = now
            time.sleep(0.5)
        path = self.look(name)
        self.ready()
        if not self.image.convert("L").getbbox():
            raise game.Stop(f"{path} is black")
        self.say(f"{self.saved_hour} {path.name}  {purpose}")

    def find(self, control, box):
        point = locate(self.image, self.art[control], box)
        if not point:
            self.misses(f"{self.doing}: no {control} button found in {box}")
        return point

    def button(self, control, box):
        point = self.find(control, box)
        if point:
            self.click(*point)
        return point

    def key(self, key):
        self.ready()
        self.game.key(0x1B if key == "ESC" else ord(key))
        self.say(f"Key {key}")

    def mouse(self, action, x, y, *extra):
        self.ready()
        px, py = outer_point(window_box(self.game.window), x, y)
        self.say(f"{action} {x},{y} (outer {px},{py})")
        self.powershell("smoke.ps1", "-Action", action, "-GameExe", self.asked.game,
                        "-UserDirectory", self.profile, "-GameId", self.game.process, "-CaptureRoot", self.out,
                        "-BinaryDirectory", self.asked.bin, "-X", px, "-Y", py, *extra)

    def click(self, x, y):
        # The game takes the press at once and acts on it with the next movement of the pointer only: a designer stood ready and unseen for as long as the pointer lay still.
        self.mouse("Click", x, y)
        time.sleep(0.15)
        self.mouse("Move", x - 3, y - 3)

    def move(self, x, y):
        self.mouse("Move", x, y)

    def wheel(self, x, y):
        self.mouse("Wheel", x, y, "-Delta", -4)

    def event(self, key):
        self.console(f"event {key} USA")

    def console(self, text):
        self.ready()
        self.say(f"Console {text}")
        self.type_word(text)

    def record(self, war):
        player = self.who_plays()
        # Both named saves have the USA at 68 (Z4 next2 run01 and run07).
        self.expect(player.said.startswith("played 68,") and "people play 68," in player.said,
                    player.said, stop=True)
        while self.present()["speed"] > 0:
            speed = self.present()["speed"]
            self.game.key(game.MINUS)
            self.wait(lambda: self.present()["speed"] < speed, 5, "one speed step down")
        start = self.saved_hour
        if not self.attach("today", name="player"):
            raise game.Stop(f"Recorder failed to start: {self.complaint()}")
        try:
            follow_up(self, war)
            self.wait(lambda: (self.status().get("last_hour") or -1) >= self.saved_hour - 1,
                      60, "the last complete hour was sampled")
        finally:
            recording, _ = self.todays_ends()
        self.is_unbroken(recording, start, self.saved_hour - 1)
        self.go_on()
        self.say(f"Compare {recording} with the player pictures")
        if not war:
            # PeaceConferences is daily. A new recording samples the paused window now.
            if not self.attach("today", name="peace"):
                raise game.Stop(f"Paused recorder failed to start: {self.complaint()}")
            try:
                self.shot("peace-held", "Paused conference at the fresh whole-world sample")
            finally:
                paused, _ = self.todays_ends()
            self.is_unbroken(paused, self.saved_hour, self.saved_hour)
            self.go_on()
            self.say(f"Compare {paused} with peace-held.png")


def play(asked, save, art):
    import tickets
    if "game" not in tickets.held():
        raise game.Stop("Use python tools/blood.py ticket game --why ... -- python parity/panels-2.py play ...")
    if "-" in str(asked.profiles.resolve()):
        raise game.Stop("The game splits userdir at a hyphen. Use a hyphen-free scratch path for --profiles.")
    if not (asked.bin / "battleplan-cli.exe").is_file():
        raise game.Stop("A clock-capable battleplan-cli.exe is required in --bin")
    # Run normalises its path arguments to strings. Give each save its own copy.
    launch = argparse.Namespace(**vars(asked), save=save, other_save=None)
    if asked.follow_up:
        launch.out, launch.runs = asked.bin.parent, asked.out
    run = Panels(launch)
    try:
        run.art = art
        run.saved_hour = head_of(save)[0]
        run.say(f"{save.name}, {game.date_of(run.saved_hour)}, {run.out}")
        run.launch(observes=False)
        if asked.follow_up:
            run.record(save.name == SAVES[1])
        else:
            tour(run, save.name == SAVES[1])
        run.say(f"End of pictures. Inspect the PNGs. Missing: {run.not_shown}")
    except (game.Stop, OSError) as why:
        run.say(f"Stopped during {run.doing}: {why}")
        raise
    finally:
        run.watchdog.cancel()
        run.over.set()
        run.end()


class Rehearsal:
    """Exercise the same steps without constructing a Run or touching a window."""
    button = Panels.button
    click, move, wheel = Panels.click, Panels.move, Panels.wheel

    def __init__(self, art):
        self.art = art
        self.names = []
        self.actions = []

    def await_close(self, box):
        self.actions.append("await")

    def shot(self, name, purpose):
        assert name not in self.names and purpose
        self.names.append(name)
        print(f"{name}.png  {purpose}")

    def find(self, control, box):
        # Simulate a 125% DPI round trip with a button pasted inside the search area.
        strip = self.art[control]
        tile = strip[0]
        image = Image.new("RGB", SIZE, "#444444")
        x = (box[0] + box[2] - tile.width) // 2
        y = (box[1] + box[3] - tile.height) // 2
        image.paste(tile, (x, y), tile)
        image = image.resize((1600, 900)).resize(SIZE)
        point = locate(image, strip, box)
        assert point and abs(point[0] - x - tile.width // 2) <= 2 and abs(point[1] - y - tile.height // 2) <= 2, (control, point)
        return point

    def key(self, name):
        self.actions.append(name)

    def mouse(self, action, x, y, *extra):
        outer_point((10, 39, 1610, 939), x, y)
        self.actions.append(action)

    def event(self, key):
        self.actions.append(key)

    def console(self, text):
        self.actions.append(text)

    def advance(self):
        self.actions.append("step")

    def scroll_stocks(self):
        self.wheel(300, 360)
        self.shot("stockpiles-1", "Next rows")

    def check_reply(self, box):
        self.actions.append("check reply")

    def conference(self):
        self.shot("peace", "Check capitulation")
        self.find("victory", CONFERENCE)

    def misses(self, reason):
        print("Unavailable:", reason)


def archived(art, pictures):
    """Check the click targets against the earlier 125% DPI panel run."""
    for name, control, box, expected in [
        ("run01/gun", "close", (977, 115, 1040, 164), (1009, 135)),
        ("run01/organisations", "close", (750, 40, 835, 130), (793, 100)),
        ("run03/tank-list", "variant", SHERMAN, (984, 392)),
        ("run01/event", "option", EVENT_REPLY, (597, 320)),
        ("run01/state", "option", EVENT_REPLY, None),
        ("run03/news", "option", NEWS_REPLY, None),
        ("run03/news", "masthead", NEWS_TITLE, None),
        ("run01/map", "victory", CONFERENCE, None),
    ]:
        with Image.open(pictures / (name + ".png")) as source:
            image = source.crop((10, 39, 1610, 939)).convert("RGB").resize(SIZE)
        found = locate(image, art[control], box)
        print(name, control, found)
        assert found == expected, (name, control, found, expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("action", choices=["check", "play"])
    parser.add_argument("--game", type=Path, required=True)
    parser.add_argument("--saves", type=Path, required=True)
    parser.add_argument("--sample", type=Path, help="Optional 125%% DPI Z4 picture of the initial USA map")
    parser.add_argument("--pictures", type=Path, help="Optional previous panel captures with run01 and run03")
    parser.add_argument("--profiles", type=Path)
    parser.add_argument("--bin", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--war", action="store_true", help="Only the save of 1942")
    parser.add_argument("--follow-up", action="store_true", help="Record player stockpiles, designs, events and a surrender")
    parser.add_argument("--limit", type=float, default=30, help="Minutes per save")
    args = parser.parse_args()
    if not args.game.is_file():
        parser.error("--game must name the test copy of hoi4.exe")
    art = buttons(args.game.parent)
    saves = [args.saves / name for name in SAVES]
    for save in saves:
        print(save.name, game.date_of(head_of(save)[0]), flush=True)
    if args.action == "check":
        if args.pictures:
            archived(art, args.pictures)
        if args.sample:
            with Image.open(args.sample) as source:
                image = source.crop((10, 39, 1610, 939)).resize(SIZE)
            for name in TOP:
                point = locate(image, art[name], TOOLBAR)
                print(name, point)
                assert point
            assert not locate(image, art["variant"], (925, 175, 1025, 695))
        for war in (False, True):
            run = Rehearsal(art)
            tour(run, war)
            assert set(LINES).issubset(run.names) and run.actions[-1] == ("news.1" if war else "usa.1")
            print(f"Rehearsed {len(run.names)} pictures and {len(run.actions)} actions")
            run = Rehearsal(art)
            follow_up(run, war)
            name = "news" if war else "event"
            assert {name, name + "-reply", "stockpiles", "after"}.issubset(run.names)
            assert run.actions.count("step") == 4 and "check reply" in run.actions
            assert ({"tank", "tank-slot"} if war else {"organisation", "funds", "peace"}).issubset(run.names)
            print(f"Rehearsed player recording with {len(run.names)} pictures and {len(run.actions)} actions")
        return
    if not (args.bin and args.profiles and args.out):
        parser.error("play requires --bin, --profiles and --out")
    args.bin = args.bin.resolve()
    if args.follow_up:
        for path in (args.bin / "collector.dll", args.bin.parent / "parity_z4.exe"):
            if not path.is_file():
                parser.error(f"Use the Z4 bin_today folder for --follow-up, missing {path}")
    ctypes.windll.user32.SetProcessDPIAware()
    for save in saves[1:] if args.war else saves:
        for _ in range(60):  # the game before needs some seconds to go
            if not subprocess.run(["tasklist", "/FI", "IMAGENAME eq hoi4.exe", "/NH"], capture_output=True, text=True).stdout.count("hoi4.exe"):
                break
            time.sleep(2)
        play(args, save, art)


if __name__ == "__main__":
    try:
        main()
    except game.Stop as error:
        sys.exit(str(error))
