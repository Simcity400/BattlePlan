// HarfBuzz as one source file, without the parts that no text of ours reaches: reading and writing buffers as text, drawing,
// names and formulas of a font, and what the environment could change behind our back.
#define HB_NO_ATEXIT
#define HB_NO_BUFFER_MESSAGE
#define HB_NO_BUFFER_SERIALIZE
#define HB_NO_BUFFER_VERIFY
#define HB_NO_DRAW
#define HB_NO_ERRNO
#define HB_NO_GETENV
#define HB_NO_MATH
#define HB_NO_META
#define HB_NO_MMAP
#define HB_NO_NAME
#define HB_NO_OPEN
#define HB_NO_OT_FETCH
#define HB_NO_PAINT
#define HB_NO_SETLOCALE
#define HB_NO_STYLE

// Keep assertion locations in the shipped programs without embedding the build machine's directories.
#ifdef __FILE_NAME__
#undef __FILE__
#define __FILE__ __FILE_NAME__
#endif

// Below, HarfBuzz is bent to what harfrust 0.13.3 does, which laid the text of the Rust app.
#include "hb.hh"

// The compiler takes this file for the whole program (-fwhole-program) and leaves out every function that nobody here calls. HarfBuzz
// has hundreds more. These are the ones that shape/harfbuzz.blood names; one that is missing here is missing for the linker.
#define CALLED_FROM_BLOOD extern "C" __attribute__((externally_visible))
CALLED_FROM_BLOOD decltype(hb_blob_create) hb_blob_create;
CALLED_FROM_BLOOD decltype(hb_blob_destroy) hb_blob_destroy;
CALLED_FROM_BLOOD decltype(hb_buffer_add_utf8) hb_buffer_add_utf8;
CALLED_FROM_BLOOD decltype(hb_buffer_create) hb_buffer_create;
CALLED_FROM_BLOOD decltype(hb_buffer_destroy) hb_buffer_destroy;
CALLED_FROM_BLOOD decltype(hb_buffer_get_glyph_infos) hb_buffer_get_glyph_infos;
CALLED_FROM_BLOOD decltype(hb_buffer_get_glyph_positions) hb_buffer_get_glyph_positions;
CALLED_FROM_BLOOD decltype(hb_buffer_get_length) hb_buffer_get_length;
CALLED_FROM_BLOOD decltype(hb_buffer_get_script) hb_buffer_get_script;
CALLED_FROM_BLOOD decltype(hb_buffer_guess_segment_properties) hb_buffer_guess_segment_properties;
CALLED_FROM_BLOOD decltype(hb_buffer_set_direction) hb_buffer_set_direction;
CALLED_FROM_BLOOD decltype(hb_buffer_set_flags) hb_buffer_set_flags;
CALLED_FROM_BLOOD decltype(hb_buffer_set_language) hb_buffer_set_language;
CALLED_FROM_BLOOD decltype(hb_buffer_set_script) hb_buffer_set_script;
CALLED_FROM_BLOOD decltype(hb_face_create) hb_face_create;
CALLED_FROM_BLOOD decltype(hb_face_destroy) hb_face_destroy;
CALLED_FROM_BLOOD decltype(hb_font_create) hb_font_create;
CALLED_FROM_BLOOD decltype(hb_font_destroy) hb_font_destroy;
CALLED_FROM_BLOOD decltype(hb_font_make_immutable) hb_font_make_immutable;
CALLED_FROM_BLOOD decltype(hb_font_set_var_coords_normalized) hb_font_set_var_coords_normalized;
CALLED_FROM_BLOOD decltype(hb_shape) hb_shape;

// Forms that a font swaps in for some weights: harfrust does not look for them where every axis is at its usual place.
static void glyph_find_forms(hb_face_t *face, hb_tag_t table, const int *place, unsigned axes, unsigned *found) {
  bool usual = true;
  for (unsigned i = 0; i < axes; i++) usual = usual && !place[i];
  if (usual) *found = HB_OT_LAYOUT_NO_VARIATIONS_INDEX;
  else hb_ot_layout_table_find_feature_variations(face, table, place, axes, found);
}
#define hb_ot_layout_table_find_feature_variations glyph_find_forms
#include "hb-ot-shape.hh"
#undef hb_ot_layout_table_find_feature_variations

// The change of a kern between two weights is rounded away from zero when it lies halfway.
// HarfBuzz rounds it up, with a macro in place of C's function. Everywhere else both round up.
#include "hb-face.hh"
#undef roundf
#include "hb-font.hh"
#define roundf(x) _hb_roundf(x)

// The place where a mark sits on a letter also changes with the weight. HarfBuzz rounds that change by itself, harfrust only
// the way between the two places, away from zero.
#include "hb-ot-layout.hh"
#include "hb-open-type.hh"
#include "hb-set.hh"
#include "hb-bimap.hh"
#include "hb-cache.hh"
#include "OT/Layout/Common/Coverage.hh"
#include "OT/Layout/types.hh"
struct glyph_change {
  float exact;
  glyph_change(float exact) : exact(exact) {}
  operator hb_position_t() const { return (hb_position_t) (roundf)(exact); }
};
static float &operator+=(float &place, glyph_change change) { return place += change.exact; }
#define hb_position_t glyph_change
#define em_scalef_x em_fscalef_x
#define em_scalef_y em_fscalef_y
#include "hb-ot-layout-common.hh"
#undef hb_position_t
#undef em_scalef_x
#undef em_scalef_y
#include "hb-ot-layout-gsubgpos.hh"
#include "OT/Layout/GPOS/Common.hh"
#include "OT/Layout/GPOS/Anchor.hh"
#undef roundf
#include "OT/Layout/GPOS/MarkArray.hh"
// The two ends of joined letters it rounds one by one.
static void glyph_round(float *x, float *y) {
  *x = roundf(*x);
  *y = roundf(*y);
}
#define get_anchor(c, glyph, x, y) get_anchor(c, glyph, x, y); glyph_round(x, y)
#include "OT/Layout/GPOS/CursivePosFormat1.hh"
#undef get_anchor
#define roundf(x) _hb_roundf(x)

// harfrust leaves the order of signs in a syllable that is built on a symbol, where HarfBuzz moves its vowels to the front.
// The list of the syllables to put in order is the only place that asks for the flag of a kind of syllable.
#include "hb-ot-shaper-use-machine.hh"
static constexpr uint32_t glyph_flag(use_syllable_type_t kind) { return kind == use_symbol_cluster ? 0 : 1u << kind; }
template <typename T> static constexpr uint32_t glyph_flag(T bit) { return 1u << (unsigned) bit; }
#undef FLAG
#define FLAG(x) (glyph_flag (x))

#undef HB_MODIFIED_COMBINING_CLASS_CCC84
#undef HB_MODIFIED_COMBINING_CLASS_CCC91
#define HB_MODIFIED_COMBINING_CLASS_CCC84 0
#define HB_MODIFIED_COMBINING_CLASS_CCC91 0

// The space keeps HarfBuzz in one piece. Our compiler takes a line without it as a list and compiles its files one by one, each with all
// the headers again: 155 seconds of a processor where the whole takes 55, and no piece knows what the others don't call.
# include "harfbuzz.cc"

// The advance and the box of a glyph as harfrust takes them. A mark that the font cannot place itself goes by the box in the
// glyph's head. In a font that varies or has no `glyf` table it stays where it is, unless it or its letter draws nothing.
struct glyph_measures {
  hb_blob_t *outlines, *places;
  bool wide_places;
  unsigned glyphs;
  unsigned count;
  int32_t advances[1];
};

static void glyph_measures_free(void *data) {
  glyph_measures *m = (glyph_measures *) data;
  hb_blob_destroy(m->outlines);
  hb_blob_destroy(m->places);
  free(m);
}

static hb_position_t glyph_advance(hb_font_t *font, void *data, hb_codepoint_t glyph, void *) {
  const glyph_measures *m = (const glyph_measures *) data;
  if (glyph < m->count) return m->advances[glyph];
  // A malformed cmap can name a glyph beyond maxp. Harfrust uses the last horizontal
  // metric there. Keep the glyph ID for shaping and bound only the metric lookup.
  if (!m->glyphs) return 0;
  return hb_font_get_glyph_h_advance(hb_font_get_parent(font), hb_min(glyph, m->glyphs - 1));
}

static uint32_t glyph_place(const uint8_t *at, bool wide) {
  return wide ? (uint32_t) at[0] << 24 | at[1] << 16 | at[2] << 8 | at[3] : (uint32_t) (at[0] << 8 | at[1]) * 2;
}

static hb_bool_t glyph_box(hb_font_t *, void *data, hb_codepoint_t glyph, hb_glyph_extents_t *box, void *) {
  const glyph_measures *m = (const glyph_measures *) data;
  unsigned places_len, len;
  const uint8_t *places = (const uint8_t *) hb_blob_get_data(m->places, &places_len);
  const uint8_t *outlines = (const uint8_t *) hb_blob_get_data(m->outlines, &len);
  unsigned size = m->wide_places ? 4 : 2;
  if (!len || (uint64_t) (glyph + 2ull) * size > places_len) return false;
  uint32_t from = glyph_place(places + (size_t) glyph * size, m->wide_places);
  uint32_t to = glyph_place(places + (size_t) (glyph + 1) * size, m->wide_places);
  memset(box, 0, sizeof *box);
  if (from == to) return true;
  if (m->count || from > to || to > len || to - from < 10) return false;
  const uint8_t *head = outlines + from;
  int side[4];
  for (int i = 0; i < 4; i++) side[i] = (int16_t) (head[2 + i * 2] << 8 | head[3 + i * 2]);
  box->x_bearing = side[0];
  box->y_bearing = side[3];
  box->width = side[2] - side[0];
  box->height = side[1] - side[3];
  return true;
}

// `advances` is empty where nothing varies: HarfBuzz reads the font's own then.
CALLED_FROM_BLOOD hb_font_t *glyph_font_measured(hb_font_t *font, const int32_t *advances, unsigned count) {
  glyph_measures *m = (glyph_measures *) malloc(sizeof(glyph_measures) + (size_t) count * sizeof(int32_t));
  if (!m) return hb_font_reference(font);
  hb_face_t *face = hb_font_get_face(font);
  m->outlines = hb_face_reference_table(face, HB_TAG('g', 'l', 'y', 'f'));
  m->places = hb_face_reference_table(face, HB_TAG('l', 'o', 'c', 'a'));
  hb_blob_t *head = hb_face_reference_table(face, HB_TAG('h', 'e', 'a', 'd'));
  unsigned head_len;
  const char *at = hb_blob_get_data(head, &head_len);
  m->wide_places = head_len >= 52 && (at[50] || at[51]);
  hb_blob_destroy(head);
  m->glyphs = hb_face_get_glyph_count(face);
  m->count = count;
  if (count) memcpy(m->advances, advances, (size_t) count * sizeof(int32_t));
  hb_font_funcs_t *funcs = hb_font_funcs_create();
  hb_font_funcs_set_glyph_h_advance_func(funcs, glyph_advance, nullptr, nullptr);
  hb_font_funcs_set_glyph_extents_func(funcs, glyph_box, nullptr, nullptr);
  hb_font_t *measured = hb_font_create_sub_font(font);
  hb_font_set_funcs(measured, funcs, m, glyph_measures_free);
  hb_font_funcs_destroy(funcs);
  return measured;
}

struct glyph_run_out {
  uint32_t glyph;
  uint32_t cluster;
  int32_t advance;
  int32_t x;
  int32_t y;
};

struct glyph_thread_buf {
  hb_buffer_t *buf = nullptr;
  ~glyph_thread_buf() { if (buf) hb_buffer_destroy(buf); }
  hb_buffer_t *get() {
    if (!buf) buf = hb_buffer_create();
    else hb_buffer_clear_contents(buf);
    return buf;
  }
};

static thread_local glyph_thread_buf glyph_tls_buf;

CALLED_FROM_BLOOD uint32_t glyph_shape_into(
    hb_font_t *font, const char *text, int32_t len, uint32_t flags,
    int32_t rtl, uint32_t script, int32_t equal_digits, int32_t alone,
    glyph_run_out *out, uint32_t cap) {
  hb_buffer_t *buf = glyph_tls_buf.get();
  hb_buffer_set_flags(buf, (hb_buffer_flags_t) flags);
  hb_buffer_add_utf8(buf, text, len, 0, len);
  hb_buffer_guess_segment_properties(buf);
  hb_buffer_set_language(buf, HB_LANGUAGE_INVALID);
  if (!alone) {
    hb_buffer_set_direction(buf, rtl ? HB_DIRECTION_RTL : HB_DIRECTION_LTR);
    if (script) hb_buffer_set_script(buf, (hb_script_t) script);
    else if (rtl && (uint32_t) hb_buffer_get_script(buf) == 0u) hb_buffer_set_script(buf, (hb_script_t) 0x52756e72u);
  }
  static const hb_feature_t tnum = { HB_TAG('t', 'n', 'u', 'm'), 1, 0, 0xffffffffu };
  hb_shape(font, buf, equal_digits ? &tnum : nullptr, equal_digits ? 1u : 0u);
  unsigned count = 0;
  const hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(buf, &count);
  const hb_glyph_position_t *pos = hb_buffer_get_glyph_positions(buf, &count);
  unsigned copy = count < cap ? count : cap;
  for (unsigned i = 0; i < copy; i++) {
    out[i].glyph = infos[i].codepoint;
    out[i].cluster = infos[i].cluster;
    out[i].advance = pos[i].x_advance;
    out[i].x = pos[i].x_offset;
    out[i].y = pos[i].y_offset;
  }
  return count;
}

CALLED_FROM_BLOOD void glyph_copy_run(glyph_run_out *out, uint32_t cap) {
  hb_buffer_t *buf = glyph_tls_buf.buf;
  if (!buf) return;
  unsigned count = 0;
  const hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(buf, &count);
  const hb_glyph_position_t *pos = hb_buffer_get_glyph_positions(buf, &count);
  unsigned copy = count < cap ? count : cap;
  for (unsigned i = 0; i < copy; i++) {
    out[i].glyph = infos[i].codepoint;
    out[i].cluster = infos[i].cluster;
    out[i].advance = pos[i].x_advance;
    out[i].x = pos[i].x_offset;
    out[i].y = pos[i].y_offset;
  }
}
