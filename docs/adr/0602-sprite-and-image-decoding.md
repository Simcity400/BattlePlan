# 0602. Sprite declarations and image decoding

Sprite declarations and graphics files read from the recorded content stack, and the Blood decoders for textures, bitmaps, flag images and cursors.

## Retain native sprite registration and container interpretation

Sprite registration matches exact bytes and uses the last authored declaration in native file order. If the last declaration is refused, it still hides an earlier declaration of that name. A consumer asking only whether a name registers can still find it. Keep the parsed facts separate from the drawable projection; a progress bar can have two textures and no single texture field. Normalise layer-relative asset paths without discarding the authored text. An unrepresentable name cannot key this projection. Preserve full declaration bytes for later lookup and decode each retained declaration only on demand. A stray closing token ends its active reader; end of file closes all open readers. If a coordinate depends on an uninitialised conversion, record the refusal.

Both bitmap readers normalise row order to top-left origin. The shipped map files overreport the pixel bytes, so use the file's true length to bound the pixel array. Four-byte stride padding is separate from each row's pixels. Unspecified palette entries remain zero and declared BMP palette colours are opaque. Validate dimensions with the complete DIB header and verified file length before allocating output.

DDS surfaces preserve BC blocks and their format and colour space for direct upload. Keep the little-endian 16-bit packed layouts and sample their component fields with UNORM semantics. Cube faces use positive then negative X, Y and Z, indexed before their mip levels. A decoded RGBA image adapts to the same surface shape with one face and one level. Targa's native route accepts raw or run-length true colour without a colour map. Preserve orientation bits, 32-bit alpha and native shifting of 16-bit channels. Detect packets or reads outside the supplied buffers instead of making up bytes. A zero-sized native source may pass this stage but is refused at texture creation unless padding fills that side.

The generic image fallback selects a Blood decoder in `pkg/codec` from the file's bytes, routing JPEG to `pkg/codec/jpeg` (matching IJG 9a inverse DCT and upsampling rules) and BMP, ICO, PNG and fallback Targa to `pkg/codec/picture` and `pkg/codec/png` (WebP is rejected by `pkg/content/image/decode.blood`). Unrecognised, malformed or oversized inputs (such as bad PNG palette lengths or exaggerated dimensions) produce a named refusal instead of allocating unbounded memory, the final output is straight RGBA, and the retained format determines how zero padding samples.

Windows pointer assets are decoded only if they contain one uncompressed 32-bit cursor image per frame. The stored height includes the colour bitmap and AND mask, and the hotspot uses top-left coordinates. Animated cursor playback reads the RIFF frame and timing chunks, applies ordered frame indices and times in sixtieths of a second, then repeats. Native Linux game cursors are decoded from PNG files with hotspot (0, 0).

[Sprite reader](../../pkg/content/graphics/gfx.blood) · [BMP decoder](../../pkg/codec/picture/bmp.blood) · [DDS layouts](../../pkg/content/image/dds.blood) · [Image decode](../../pkg/content/image/decode.blood)

## Keep texture sampling consistent with the resource loader

Texture extents, compositing and colour affect sprites and map geometry. Try DDS magic first and the direct Targa reader when the logical name ends in `.tga`. For other textures, use content to select a decoder. Unsupported or undrawable formats produce a named refusal. Budget checks count the padded texels before decoding.

For DDS, preserve the classic loader's block-rounded extents and the mip prefix present before a file ends or an axis reaches one. Cubemaps store each complete chain in face order, and a file that cannot establish the whole cube is refused. Nonblock formats keep the selected layout, including unexpanded 16-bit channels. Turn X1R5G5B5's spare bit into opaque A1R5G5B5 before padding, modelling a device that supports that format. BC7 via a DX10 header is a separate supported format. It uses the logical extent and complete authored mip chain. Both zero extents produce at most two empty levels because further empty levels cannot change whether the device can create the texture. The UI's CPU expansion honours the decoder's admitted extent and samples 16-bit channels as the device does.

The client's power-of-two setting places each old level at the top-left of a new zeroed level, preserving the number of levels and copying compressed formats in whole blocks. Consumers use the padded extent for sizes and UVs. A zeroed texel samples as opaque black in a format without alpha and as transparent black where the stored zero is transparent. A padded level with zero extent cannot establish the texels the device would upload and is refused.

The direct Targa reader preserves the stored alpha byte in 32-bit images even when the descriptor declares no alpha bits. It treats the spare bit in 16-bit X1R5G5B5 pixels as opaque. The fallback also accepts Targa files identified by their footer or logical name.

The Blood JPEG reader (`pkg/codec/jpeg`) uses the fast eight-by-eight inverse DCT and disables fancy upsampling, matching IJG 9a. Adobe CMYK samples are converted to opaque RGB. Arithmetic, progressive and scaled JPEG variants stay on the same JPEG reader. [IJG licence notice](../../LICENSES/IJG-libjpeg-README.txt)

The Blood decoders in `pkg/codec` decode BMP, ICO, PNG and fallback Targa into straight RGBA. An undecodable file produces a named refusal.

[Native texture dispatch](../../pkg/content/image/decode.blood) · [DDS](../../pkg/content/image/dds.blood) · [JPEG](../../pkg/codec/jpeg/jpeg.blood) · [Picture decoders](../../pkg/codec/picture/picture.blood)

## Retain graphics reader assignment order

Replay declarations with the native reader's field-by-field consumption. A field that consumes only a scalar can leave a following block to the enclosing reader. An unknown field that skips a block can resolve script variables while skipping it. Each file has one variable table. First definitions win, quoted text remains literal, and a key without an operator can read the previous value. End-of-stream tokens, terminating NUL and host CRT conversions follow the native parser's behavior. Named refusals track the declaration when further parsing would depend on an undefined read.

Plain sprite defaults and derivatives are kept separately from their parsed fields. An empty authored effect uses the kind's default during resource initialization. Frame direction controls texture grid orientation and whether geometry rewrites the frame step. Frame direction values with no geometry case preserve their authored step. Regular and animated draws update flip and scale under different conditions. The drawing backend decides whether to add the DirectX vertex offset, and transparency flags can affect pointer hit tests independently of shader output. Preserve resource scheduling flags independently of rendered fields. An uninitialized chart size or arrow field stays absent until a known assignment. Consumers that need an unset field report a refusal. Animated map text accumulates updates to its text block and retains the geometry fields the parser writes.

Sprite variants handle their fields before passing the remaining keys to common sprite readers. The frame and corner tile variants store rates in different units and can invert an earlier value after a failed scan. Progress bar resource initialization selects its technique from whether both textures exist. Pie colors read in order from a persistent local, so a bad entry may repeat the previous color. Text colors clear the global table for each block and keep the first valid definition for a code. Refuse out-of-domain codes and unsettled end-of-stream states. Global cursor and selection offsets use the same checked projection of component writes as sprite fields.

Animation blocks retain records with a set type. Preserve their authored order, masks, texture references and frame trigger flags. The texture scale is reciprocal, with a zero setting contributing one. Resource initialization supplies a texel size only for a named texture. Eager initialization and drawing can observe an invalid texture pointer that a lazy path may never use. The parser projects the current value or returns an explicit refusal based on that later use, and keeps static and resource-initialized fields distinct. Native scalar assignments can transform an unchanged value after a failed scan, including distance squaring and degree conversion. Do not normalize malformed input into a different sequence of updates.

Use the bootstrap lookup before traversing interface graphics files in native directory order. Retain exact listed path bytes. The object registry adds the graphics directory traversal after the interface pass. Startup dynamic tokens are registered before those files are read. Parallel parsing preserves file order and the serial first-failure rule. When a visual mod's refused graphics file has a complete recorded counterpart, use that counterpart and report the substituted file.

The GUI registry batches templates in native name order. Window-local children use the first matching name, including collisions with generated names. The generated-name counter follows load order, including duplicates the native reader destroys, but skips backgrounds and inner drop-down containers. The post-load pass copies unset listed values from the parent chain. A full-screen window uses the load-time root extent, while a local viewport can determine whether a position-relative axis stays unset. Backgrounds may be kept outside regular child lists. Empty button art can come from a parent, with an unsettled parent or unusable lookup refused. Extended scrollbar backgrounds use the lookup passed to the scrollbar. Bound localisation accepts native scalar forms and preserves a missing root key as an empty result.

[Graphics declarations](../../pkg/content/gui/sprites.blood)

## Read each country flag against its atlas contract

The regular, medium and small flag sets have separate atlas defines. A flag cell must match its set's width and height, and the page must fit at least one cell before the reader computes the page count. The medium set's cloth overlay shares the flag-image decoder.

Accept uncompressed true-colour Targa files at three or four bytes per pixel with no colour map. The first stored row is the bottom row regardless of descriptor origin bits. With a nonempty identification field, compute the pixel start using its signed one-byte length plus 20. That can seek back into the header for large byte values. A negative start follows the engine's rejection and permits the next candidate. A short file can appear to succeed in the game because pixel reads are unchecked, leaving the resulting bytes undefined. The decoder and consumers distinguish that truncation from an ordinary candidate refusal and allocate output only after the full pixel range is available.

[Flag decoder](../../pkg/content/gui/flags.blood)
