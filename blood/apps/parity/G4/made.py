"""made.py GAME OUT SEED: a stack with one mod whose sounds, effects and songs were made up, for `sound play` and `sound files`.

Sounds of every rate, width and kind of number, whole and damaged; effects with every field at odd values; compressors; songs cut out of
the game's own at any byte, so that they are short and many of them end in a fault; stations that the player has switched off."""
from pathlib import Path
import random
import struct
import sys


def wave(chance):
    rate = chance.choice([8000, 11025, 16000, 22050, 32000, 44100, 44100, 44100, 48000, 96000, 37])
    channels, kind = chance.choice([1, 1, 2, 2, 2, 3]), chance.choice(["u8", "s16", "s16", "s16", "s24", "s32", "f32", "alaw", "mulaw", "odd"])
    tag, bits = {"u8": (1, 8), "s16": (1, 16), "s24": (1, 24), "s32": (1, 32), "f32": (3, 32), "alaw": (6, 8), "mulaw": (7, 8), "odd": (85, 16)}[kind]
    frames = chance.choice([0, 1, 5, 700, 1024, 3000, 20000, 60000]) if rate > 1000 else chance.choice([1, 40])
    if kind == "f32":
        data = b"".join(struct.pack("<f", chance.choice([chance.uniform(-1, 1), chance.uniform(-3, 3), float("nan"), 0.0]) if chance.random() < 0.05 else chance.uniform(-0.6, 0.6)) for _ in range(min(frames, 9000) * channels))
    else:
        data = chance.randbytes(frames * channels * bits // 8)
    block = channels * bits // 8
    head = struct.pack("<HHIIHH", tag, channels, rate, rate * block, block, bits)
    whole = b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVEfmt " + struct.pack("<I", 16) + head + b"data" + struct.pack("<I", len(data)) + data
    if chance.random() < 0.06:
        whole = whole[:chance.randrange(len(whole) + 1)]
    return whole


def number(chance, low, high):
    return chance.choice(["0", "1", f"{chance.uniform(low, high):.3f}", f"{chance.uniform(low, high):.3f}", f"{chance.uniform(low, high):.3f}"])


def compressor(chance):
    fields = [f"enabled = {chance.choice(['yes', 'yes', 'no'])}", f"pregain = {number(chance, -12, 12)}", f"postgain = {number(chance, -12, 12)}", f"ratio = {chance.uniform(1, 20):.2f}", f"threshold = {chance.uniform(-60, 0):.2f}",
              f"attacktime = {chance.choice(['0', '0.01', '0.0001', '0.3'])}", f"releasetime = {chance.choice(['0', '0.05', '1.5'])}"]
    return "{ " + " ".join(field for field in fields if chance.random() < 0.9) + " }"


def effect(chance, name, sounds, falloffs):
    lines = [f"name = {name}"]
    chosen = [chance.choice(sounds) for _ in range(chance.choice([0, 1, 1, 2, 3, 6]))]
    lines.append("sounds = { " + " ".join(f"weighted_sound = {{ sound = {sound} weight = {chance.choice([0, 1, 5, 100, -3])} }}" if chance.random() < 0.6 else f"sound = {sound}" for sound in chosen) + " }")
    yes = lambda: chance.choice(["yes", "no"])
    fields = [f"volume = {number(chance, 0, 1.4)}", f"falloff = {chance.choice(falloffs)}", f"loop = {yes()}", f"is3d = {yes()}", f"max_audible = {chance.choice([-1, 0, 1, 2, 4])}", f"max_audible_behaviour = {chance.choice(['fail', 'silent'])}",
              f"fade_in = {number(chance, 0, 2)}", f"fade_out = {number(chance, 0, 2)}", f"volume_random_offset = {{ {number(chance, -0.5, 0)} {number(chance, 0, 0.5)} }}", f"delay_random_offset = {{ {number(chance, 0, 0.5)} {number(chance, 0, 1.5)} }}",
              f"playbackrate = {chance.choice(['100', '100', '50', '133.3', '0', '-20', '100000000', '250', '0.001'])}", f"playbackrate_random_offset = {{ {number(chance, -20, 0)} {number(chance, 0, 20)} }}",
              f"looping_volume_random_offset = {yes()}", f"looping_delay_random_offset = {yes()}", f"looping_playbackrate_random_offset = {yes()}", f"random_sound_when_looping = {yes()}", f"prevent_random_repetition = {yes()}", f"polyphony = {chance.choice([0, 1, 1, 2, 3, 9])}"]
    lines += [field for field in fields if chance.random() < 0.4]
    return "soundeffect = {\n\t" + "\n\t".join(lines) + "\n}\n"


def main(game, out, seed):
    chance, mod = random.Random(seed), out / "files"
    folder, music = mod / "sound" / "made", mod / "music" / "made"
    folder.mkdir(parents=True)
    music.mkdir(parents=True)
    text, sounds, falloffs = [], [], []
    for at in range(120):
        name = f"made_{at}"
        if at % 17 != 16:
            (folder / f"{name}.wav").write_bytes(wave(chance))
        text.append(f'sound = {{ name = {name} file = "{name}.wav" volume = {number(chance, 0, 1.3)} priority = {number(chance, 0, 100)} }}\n')
        sounds.append(name)
    for at in range(14):
        falloffs.append(f"made_falloff_{at}")
        text.append(f"falloff = {{ name = made_falloff_{at} min_distance = {number(chance, 0, 60)} max_distance = {number(chance, 20, 300)} height_scale = {number(chance, 0, 2)} type = {chance.choice(['linear', 'logarithmic'])} }}\n")
    effects = [f"made_effect_{at}" for at in range(260)]
    text += [effect(chance, name, sounds, falloffs) for name in effects]
    for at in range(9):
        text.append(f"category = {{ name = made_category_{at} soundeffects = {{ {' '.join(chance.sample(effects, 24))} }} {'compressor = ' + compressor(chance) if chance.random() < 0.7 else ''} }}\n")
    text.append(f"master_compressor = {compressor(chance)}\nmusic_compressor = {compressor(chance)}\n")
    (folder / "made.asset").write_text("".join(text), encoding="utf-8", newline="\n")

    songs, tracks, lists = sorted(game.glob("music/*.ogg")), [], ['music_station = "made_station"\n']
    for at in range(24):
        whole = chance.choice(songs).read_bytes()
        cut = bytearray(whole[:chance.randrange(9000, 260000)])
        if chance.random() < 0.3:
            cut[chance.randrange(6000, len(cut))] ^= 1 << chance.randrange(8)
        if at % 11 == 10:
            cut = cut[:chance.randrange(4000)]
        (music / f"song_{at}.ogg").write_bytes(cut)
        tracks.append(f'music = {{ name = "made_song_{at}" file = "song_{at}.ogg" volume = {number(chance, 0, 1.2)} }}\n')
        if at == 12:
            lists.append('music_station = "off_station"\n')
        lists.append(f'music = {{ song = "made_song_{at}" chance = {{ base = {chance.choice([0, 1, 3])} modifier = {{ factor = 0.5 has_war = yes }} }} }}\n')
    (music / "made.asset").write_text("".join(tracks), encoding="utf-8", newline="\n")
    (music / "made.txt").write_text("".join(lists), encoding="utf-8", newline="\n")
    (out / "mod").mkdir()
    (out / "mod/made.mod").write_text(f'name="made"\nsupported_version="1.*"\npath="{mod.as_posix()}"\n')
    (out / "settings.txt").write_text('language="l_english"\n', encoding="utf-8")
    (out / "dlc_load.json").write_text('{"enabled_mods":["mod/made.mod"],"disabled_dlcs":[]}')
    if seed % 2:
        (out / "playlists").mkdir()
        (out / "playlists/settings.txt").write_text('enabled = { "made_station" }\n' if seed % 4 == 1 else "enabled = { }\n")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]), int(sys.argv[3]))
