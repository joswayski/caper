// The C ABI of Caper's shared Rust logic (apps/native/mobile/src/c_abi.rs).
// Text is UTF-8; results are flat int32 arrays the caller frees with
// caper_mobile_ints_free. See src/lib.rs for each array's layout.
#ifndef CAPER_MOBILE_H
#define CAPER_MOBILE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// UTF-8 source/destination paths and MIME type. Destination must not exist.
// Streams cleaned bytes to destination, including when the input is unchanged.
// 0 success; 1 unsupported; 2 malformed; 3 I/O failure. Partial outputs are removed.
int32_t caper_mobile_clean_metadata(const uint8_t *source, size_t source_len,
                                  const uint8_t *destination, size_t destination_len,
                                  const uint8_t *mime, size_t mime_len);

typedef struct {
  int32_t *data;
  size_t len;
} CaperMobileInts;

// Five values per visible span: utf16 start, utf16 end, utf8 start, utf8 end,
// style bits (1 bold, 2 italic, 4 underline, 8 strikethrough, 16 spoiler,
// 32 quote, 64 code, 128 code block).
CaperMobileInts caper_mobile_format_spans(const uint8_t *utf8, size_t len);
// Six values per message block: kind (0 prose, 1 code block), utf16 start,
// utf16 end, utf8 start, utf8 end, lang_flags (language id in bits 0..8, 256 if auto-detected).
CaperMobileInts caper_mobile_code_blocks(const uint8_t *utf8, size_t len);
// Five values per syntax token: utf16 start, utf16 end, utf8 start, utf8 end,
// token kind (0 plain, 1 keyword, 2 string, 3 comment, 4 number, 5 type,
// 6 function, 7 attribute, 8 addition, 9 deletion).
CaperMobileInts caper_mobile_highlight_code(const uint8_t *utf8, size_t len, int32_t language);
// Five values per link: utf16 start, utf16 end, utf8 start, utf8 end, scheme
// (8 https://, 7 http://, 0 www.).
CaperMobileInts caper_mobile_link_spans(const uint8_t *utf8, size_t len);
// Four values per @mention token: utf16 start, utf16 end, utf8 start, utf8 end.
CaperMobileInts caper_mobile_mention_spans(const uint8_t *utf8, size_t len);
// An edit-history comparison's highlights: the number of before spans, then
// four values per highlighted span (utf16 start, utf16 end, utf8 start, utf8
// end), before spans first.
CaperMobileInts caper_mobile_history_diff_spans(const uint8_t *before, size_t before_len, const uint8_t *after,
                                                size_t after_len);
// One composer edit (shared/messages/composer.rs). start and end are UTF-16
// offsets into next; continuing is the previous edit's pending style when this
// edit types at the caret it left, else -1. Returns the UTF-16 start, end and
// pending style, then the edited text's UTF-16 code units.
CaperMobileInts caper_mobile_composer_edit(const uint8_t *previous, size_t previous_len, const uint8_t *next,
                                           size_t next_len, int32_t start, int32_t end, int32_t continuing);
// A toolbar style toggle (shared/messages/composer.rs) for the UTF-16 selection
// start..end: the new UTF-16 start and end, then the new text's UTF-16 code
// units, or none when the selection cannot take that style.
CaperMobileInts caper_mobile_composer_toggle(const uint8_t *utf8, size_t len, int32_t start, int32_t end,
                                             int32_t style);
// The style bits any visible character of the UTF-16 selection start..end has.
int32_t caper_mobile_selection_styles(const uint8_t *utf8, size_t len, int32_t start, int32_t end);
// Packed formatting toolbar masks for UTF-16 selection start..end: active styles in bits 0..7,
// allowed toggle styles in bits 8..15.
int32_t caper_mobile_selection_toolbar_masks(const uint8_t *utf8, size_t len, int32_t start, int32_t end);
// Loads shared/emoji/catalog.json as the app ships it; false when the bytes are not a catalog.
bool caper_mobile_emoji_catalog(const uint8_t *json, size_t len);
// The `:` token with the caret at UTF-16 offset `caret`: its UTF-16 source range, then its query.
CaperMobileInts caper_mobile_emoji_token(const uint8_t *utf8, size_t len, int32_t caret);
// Positions in the loaded catalog web offers for `query`, best first.
CaperMobileInts caper_mobile_emoji_suggestions(const uint8_t *utf8, size_t len);
void caper_mobile_ints_free(CaperMobileInts ints);
// Whether a display or space name holds a character names may not.
bool caper_mobile_name_has_hidden(const uint8_t *utf8, size_t len);
// Web's normalizeChannelName: one ASCII character per value.
CaperMobileInts caper_mobile_channel_name(const uint8_t *utf8, size_t len);
// Web's channelNameError (channel) or spaceNameError: the message's ASCII
// characters, or none when the name is valid.
CaperMobileInts caper_mobile_name_error(const uint8_t *utf8, size_t len, bool channel);
// The space name web sends (name.trim()): utf16 start, utf16 end, utf8 start, utf8 end.
CaperMobileInts caper_mobile_space_name(const uint8_t *utf8, size_t len);
// Web's inviteCode: the invite code's ASCII characters, or none. Only
// the code: clients join through their configured API origin.
CaperMobileInts caper_mobile_invite_code(const uint8_t *utf8, size_t len);
// A message link's "<channel>/<message>" ASCII characters, or none. Only
// caper.chat hosts and caper://m/ count (shared/messages/message_links.rs).
CaperMobileInts caper_mobile_message_link(const uint8_t *utf8, size_t len);

#endif
