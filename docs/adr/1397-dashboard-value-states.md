# 1397. Dashboard value states

The dashboard distinguishes a known value, including a real zero, from a reading that was not recorded and a calculation that does not apply. A missing input carries its reason. A ratio with recorded inputs and a zero denominator does not apply. A state the game itself holds is read as that state, never as a missing reading: an order the game holds no deployment province for, a division whose maximum training the game holds at zero, and a template the game holds obsolete with no date are not applicable, each with the game's state as its reason.

## Shown decimals truncate as the game's fixed-point text does

The game writes a fixed5 figure as text through `format_fixed5`, which keeps the requested decimals and drops the rest toward zero, so 474.84 at no decimals reads 474. Its localisation values (`$VALUE|N$`) use the same writer for fixed5, while float, double and Q15 values go through a rounding floating format. Recorded figures are fixed5, so the shared formatter truncates toward zero too. Where a game screen rounds a fixed5 figure before showing it, as the trade screen does with `Fixed5RoundToInteger`, the dataset holds the rounded figure and the formatter shows it unchanged.
