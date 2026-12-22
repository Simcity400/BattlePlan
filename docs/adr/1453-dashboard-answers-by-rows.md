# 1453. Dashboard answers by rows

## Context

A dashboard widget shows a few rows of a dataset at one hour: the production lines of the followed country, not the world's. Its dataset was answered as the whole table all the same. A stored form is laid out by hour (a snapshot of every key and a change log per column), so reading one hour builds every row, and the answer then unpacks and names every row before the view throws most of them away.

On a 65,107-hour recording that costs 8 ms for the production lines table (435 rows, of which the followed country has about ten) and 11 to 16 ms for a table of 21,000 rows, on every change of the shown hour, in either direction. Serving the same storm of state changes from recorded answers showed the answers are 70 to 80% of a change's time: 62 ms per change with answers computed, 17.5 ms with answers free.

## Decision

**A view says which rows it shows, and the dataset instance carries it.** A read may name a country option with `views::Param::Owned`; `View::sources` then asks for `Instance::only("TAG#")`, the rows whose keys begin with the tag. The prefix is part of the instance's identity (a source, a kept answer and a prewarmed answer are per prefix) and no part of its name, so the stored form is the same one. A change of country is a different instance and asks again. The production lines table and the two spending views that list a country's lines do so, so a page of them no longer asks for the whole table at all.

**A Points form is also kept by row, in a rows file.** `recording_format::rows` holds a directory of row keys in order and, per row, the hours it lived, its rank at the hours it changed, and each cell with only the hours that cell changed; a row is compressed on its own. A key prefix finds its rows by binary search and a row answers any hour by a search within it, the same in either direction and at any distance. `recorder_forms::rows::build` writes one from the stored form's own change history, stretch by stretch, and records how the form stood in each stretch.

**A rows file is only kept when it is exact.** `build` refuses, by name, what it cannot describe: a column that moves as a whole or a standing that changes inside a stretch, two rows under one key, a key that changes, a form whose columns change, a dark stretch that shows rows, and a form that unites its rows across a join (rows from before the join show through it). Before a file is published it is read back against the stored form at the last hour of every stretch. A form with no rows file is answered whole, as before.

**The rows file is written when the form is, by the job that derives it.** When the first-open job has stored a shard it builds the rows files of that shard's forms before it announces the shard, for the forms some view reads by rows (`catalogue::read_by_rows`) and the lines being shown (the main line and any line already answered); a live line has none. The file lives beside the form's shards in the recording's form cache folder, named by the form, its version, the line and its column layout, and is evicted with that folder. A reader only opens it: nothing is built while the dashboard is in use, and a form or line with no file is answered whole. The build stops between reads when the job is cancelled. Production lines went up a version so that recordings derived before this are derived again with their rows file.

**An answer by rows reads only the rows asked for.** The rows of a prefix are read once and stay with the kept answer for that instance. The answer takes its cells from them, resolves names and art for those rows alone, and takes its standing from the rows file. It is reused while no row under the prefix changed between the two hours. A kept answer is only reused by the same kind of read: one made whole is not handed to a read by rows.

**A chart that is not stored reads only what its lines are made of.** Such a chart (`recorder_forms::series_rows`) folds its dataset over the whole campaign, piece by piece, each piece starting from every row its tables hold. The fold is told it is only wanted for its lines (`Fold::series_only`) and may name the inputs they need (`Fold::series_inputs`): only those tables and columns are read. A dataset that names none reads all its inputs, as before. The equipment stockpile names nine of its nineteen; the other ten serve only the names and pictures of designs in its table. An input left out by mistake would be a wrong line and no error, so a dataset names its inputs only with a comparison of its lines against a fold that reads them all.

**Only a load or a gap cuts such a chart.** A table that stops being complete, or is complete again, used to end a piece, and the next one began by loading every row of every table. On the 65,107-hour recording the designs are incomplete for a few hours about once a month, which made 136 pieces. It is now a change inside a piece: at that hour the table is loaded again and the fold is told its standing, so the hours stay as incomplete as they are. Long campaigns are cut by the number of processors instead of every 2,048 hours. A table whose changes cannot be told one by one is refused by name; no dataset read this way has one.

**What a chart keeps on disk is told apart by its rows.** An instance's name leaves its rows out, so two countries' charts have one name. The key of the kept buckets holds both.

## Consequences

- Production lines for one country is answered in about 0.1 ms instead of 8 ms, with the stored table not read at all, and the page draws the same picture.
- A rows file costs disk in the form cache (3.3 MB for production lines beside a 5.6 MB shard) and, at first open, one more pass over the stored form (six seconds of one job thread for the largest forms). Writing it from the fold's own output would remove that pass.
- Only views that name the rows they show gain. A view that sorts or totals over the whole table still asks for it whole.
- Rows files are per line, so a branch other than the main one that is first shown after the recording was derived is answered whole. A rows file per stretch would serve every line from one build.
- Datasets folded live at the asked hour (leaders, designs, stockpile, factories) are not forms and gain nothing until they are stored.
- `dashboard_live::Ask` lost its `sort` and `rows` fields, which nothing read.
