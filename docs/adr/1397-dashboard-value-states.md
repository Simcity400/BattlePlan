# 1397. Dashboard value states

The dashboard distinguishes a known value, including a real zero, from a reading that was not recorded and a calculation that does not apply. A missing input carries its reason. A ratio with recorded inputs and a zero denominator does not apply. A state the game itself holds is read as that state, never as a missing reading: an order the game holds no deployment province for, a division whose maximum training the game holds at zero, and a template the game holds obsolete with no date are not applicable, each with the game's state as its reason.

## A missing whole, an unnamed part and missing art each keep their own state

A whole is never zero for want of readings: a month-columns Total over a window that holds no recorded month reads Total Not Recorded, while months recorded as zero add up to 0. An inapplicable reading is spoken as Not applicable, distinct from Not recorded, although both draw the same quiet dash. A fraction whose whole is not a figure is not spoken as a fraction: the part says its own state. A name the recording does not hold is never replaced by an internal key such as a row key, a slot id or a resource id: it takes a named fallback such as Unnamed Opponent, Unnamed War or Resource Name Not Recorded, marked as not wholly recorded with its reason, and a localised name with no text still shows its localisation key. Same-named rows are told apart by number, not by key. Art that is not recorded draws the hatched missing box in its own slot, so a missing flag never looks like the numeric dash.

An hour no session recorded (the recorder was not running, or a load missed hours) is a Recording Gap, hatched with its dates and no reason. An hour a session recorded but read only in part is not a gap: tables, time charts, timelines and lanes hatch it as Read In Part with its dates, give the data layer's reason in the hover and in speech, and their key names each kind they show.

A widget's body states are short named labels in Title Case: Not Recorded, History Not Recorded, Outside Recording with the range it covers, No Data At This Date, No Group Members, and each view's own empty label such as No Matching Raids or Every Country Scores 0. A state whose answer is an action is that action alone, such as Choose Country, never a sentence that repeats the button.

A figure the game holds at 0 for everyone is that fact, never an empty or missing state. A recording whose score multipliers zero the game score lists every country's 0 in the Game Score table, ordered by a part the game does score since a top count keeps no row at 0, its foot saying Every Country Scores 0 with the multiplier as the reason in the foot's note (ADR 1422), and the zeroed column's head giving the same reason. A chart of zeros says nothing, so the race and the lines say Every Country Scores 0 with that reason under it, and when another part is scored they offer ranking by it as their one button, such as Rank By Land, which sets the widget's own Rank By option. A widget never asks which country holds a shared tag: the query layer names each slot by its recorded holder at that hour (ADR 0306, ADR 0308), so there is no holder choice to offer.

A top count shows what is known to be something. A row holds no place in it while every measure it draws is nothing: zero, or a lower bound or part of zero, which says no more than zero does. A view of two sides, such as a butterfly, a balance or a net, keeps a row while either side holds something. A zero ranks only in an ascending order or above a value below zero, and the followed country stays pinned with its own value, a lower bound still a lower bound. Rows tied on the ranked measure are ordered by the view's other drawn measure before the name. Without a top every row is listed, zeros included. When every contender of a casualty list is a recorded zero, as just after a load, the list shows those zeros, the fact the game holds for everyone. Every family applies this one rule (`widget_data::value::ranks_zero` and `holds_place`).

## Shown decimals truncate as the game's fixed-point text does

The game writes a fixed5 figure as text through `format_fixed5`, which keeps the requested decimals and drops the rest toward zero, so 474.84 at no decimals reads 474. Its localisation values (`$VALUE|N$`) use the same writer for fixed5, while float, double and Q15 values go through a rounding floating format. Recorded figures are fixed5, so the shared formatter truncates toward zero too. Where a game screen rounds a fixed5 figure before showing it, as the trade screen does with `Fixed5RoundToInteger`, the dataset holds the rounded figure and the formatter shows it unchanged.

## A recorded percentage shows the decimals the game shows

In a widget's body, meaning its cells, end labels, meters, bars and legends, a recorded percentage shows as many decimals as the game itself shows for that quantity, truncated toward zero, with trailing zeros dropped. The hover card, speech and export keep every recorded digit. Where nothing shows what the game displays, the body shows one decimal. The evidence for each quantity:

| Quantity | Decimals | Evidence |
| --- | --- | --- |
| Stability, war support | 0 | The top bar writes both through `FormatFixed5Percent` with precision 0 (`CTopBar` slot 7); `DIPLOMACY_LOW_STABILITY` prints current stability as `$CURRENT\|0H%$` |
| Party popularity | 2 | `POLITICS_POPULARITY`: `$VALUE\|2$%` |
| Research progress | 1 | `RESEARCH_PROGRESS`: `$PROGRESS\|%1H$ finished` |
| Intel network strength | 0 | `INTEL_NETWORK_STRENGTH`: `$STRENGTH\|H0%%$` |
| State resistance | 0 | `RESISTANCE_VIEW_TITLE`: `$TOT\|%0-=$` |
| State compliance | 2 | `COMPLIANCE_STRENGTH`: `$TOT\|%2+$` |

Air superiority shares, naval dominance shares, convoy efficiency, autonomy progress, special project progress, fuel shares and averages over states show one decimal: the game either shows no such figure or shows it at different precisions in different places.

A dataset's own column keeps the one-decimal recorded percentage, because a recording stores its derived forms with their column formats. The view that draws the quantity names the game's decimals, so the body is the same for every recording without rebuilding stored forms.

A ledger of resource amounts follows the rule the other tables use: decimals the figure does not hold are dropped, and a figure too wide for its slot takes its compact form.

## A figure is shown whole or left to the hover

A figure in a widget's body is never cut with an ellipsis. Where it does not fit it takes its compact form; where even that does not fit it is left out and the hover card gives it. A name may be cut after a whole word. A column head takes its declared short label before it is cut, and the unit line under it shows whole or not at all, since the head's hover names the unit. A meter's note is shown whole or left out, so it is kept short: the autonomy meter's note is the score, with the tier's bounds in its hover, and the decryption meter's note falls back to its amounts' compact form when the full amounts do not fit, which its hover still gives.

## A table row's hover card adds to the row

A row's hover card adds to the row and never repeats it. It lists a column the row does not show in full: the column is hidden, its text is cut, its figure is abbreviated (the card gives the full figure), or it shows pictures (the card gives their names). Of a column the row shows whole it lists only a value with a state (not recorded, partial, a lower bound, pending, not applicable or withheld), as the row shows it, with the reason drawn on a quiet line beneath, and the figure's own extra lines. A reason that two or more such values in the row share is said once for the row, and those values are not listed: the eAPM row over a recording gap, whose four figures all carry the gap, has a card that says the gap once. A value under keyboard focus is always listed. A figure or name the row shows whole and exact is not listed. A withheld rank keeps its reason. A row with nothing to add has no card, except a dated row, whose card gives the hour its date stands for. The card's heading is as wide as its date, so the date is never cut.

Every dashboard widget's card draws reasons the same way, through `Tooltip::lines`: a stateful line is followed by its reason, consecutive lines that share a reason are followed by it once, and a card says each reason only once: a later line with a reason already said carries none. The card's note keeps only what the card has not said, each fact on its own line, so a note line that repeats a stated reason is left out (`Tooltip::shown_note`). A reason is drawn only when it is fit to show by ADR 1421's rule (`status::short_reason`: a plain sentence, no path, key or debug text); otherwise the card says the state in words (Not Recorded, Part Not Recorded, Pending, Not Applicable), and a not-recorded or partial value's full reason goes to the missing-data log as before. The battle and detail windows keep their dash, ellipsis and bare figure with no reason drawn, as they decided; they lay out their own rows and do not read these lines.
