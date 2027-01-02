// What a parser with one token of lookahead cannot decide, answered by reading ahead: where a
// line ends a statement, and whether a type starts here. As in the compiler, a statement that
// starts with a type and a name is a declaration.
#include "tree_sitter/parser.h"

#include <string.h>

enum Token {
	NEWLINE,
	DECLARATION_START,
	FUNCTION_LITERAL_START,
	TYPE_ARGUMENTS_START,
	RAW_STRING,
	ERROR_RECOVERY, // in no rule, so it is valid only while the parser recovers
};

enum { WORD_SIZE = 16 };

// Text with more types than this in a row is taken for no type: it bounds the recursion and
// the time for deeply nested calls.
enum { MAX_TYPES = 256 };

typedef struct {
	TSLexer *lexer;
	int depth;             // open brackets around the text; in brackets a line end is space
	int types;             // read so far
	char word[WORD_SIZE];  // the last word read, cut to the buffer
	bool word_pending;     // `word` was read, but not used yet
	bool looks_like_type;  // the last word is written like a type: `int`, `T`, `Task`
	bool only_types;       // every name so far looks like a type
	bool type_syntax;      // `[]`, `map[`, `?` or `,`: no index looks like this
} Reader;

typedef enum { NO_TYPE, TYPE, FUNCTION_LITERAL } Shape;

static const char *const KEYWORDS[] = {
	"const", "struct", "enum", "if", "else", "while", "for", "in", "break", "continue", "return",
	"switch", "case", "default", "try", "or", "mut", "use", "pub", "test", "extern", "self",
	"defer", "true", "false", "none", "some", "ok", "err",
};

static const char *const PRIMITIVE_TYPES[] = {
	"int", "i8", "i16", "i32", "u8", "u16", "u32", "u64", "f32", "f64", "bool", "str", "rune",
	"void",
};

#define LENGTH(list) (sizeof(list) / sizeof((list)[0]))

static bool contains(const char *const *list, size_t length, const char *word) {
	for (size_t i = 0; i < length; i++) {
		if (strcmp(list[i], word) == 0) return true;
	}
	return false;
}

static bool is_blank(int32_t c) { return c == ' ' || c == '\t' || c == '\r'; }

static bool is_lower(int32_t c) { return c >= 'a' && c <= 'z'; }

static bool is_upper(int32_t c) { return c >= 'A' && c <= 'Z'; }

static bool starts_word(int32_t c) { return is_lower(c) || is_upper(c) || c == '_'; }

static bool continues_word(int32_t c) { return starts_word(c) || (c >= '0' && c <= '9'); }

static void skip_line(TSLexer *lexer) {
	while (lexer->lookahead != '\n' && !lexer->eof(lexer)) lexer->advance(lexer, false);
}

static void skip_space(Reader *r) {
	TSLexer *lexer = r->lexer;
	for (;;) {
		if (is_blank(lexer->lookahead) || (r->depth > 0 && lexer->lookahead == '\n')) {
			lexer->advance(lexer, false);
		} else if (r->depth > 0 && lexer->lookahead == '/') {
			// a comment; a division is no part of a type, so skipping it loses nothing
			skip_line(lexer);
		} else {
			return;
		}
	}
}

static bool at(Reader *r, char c) {
	if (r->word_pending) return false;
	skip_space(r);
	return r->lexer->lookahead == c;
}

static bool eat(Reader *r, char c) {
	if (!at(r, c)) return false;
	r->lexer->advance(r->lexer, false);
	return true;
}

static bool open(Reader *r, char c) {
	if (!eat(r, c)) return false;
	r->depth++;
	return true;
}

static bool close(Reader *r, char c) {
	if (!at(r, c)) return false;
	r->depth--;
	return eat(r, c);
}

static bool read_word(Reader *r) {
	if (r->word_pending) {
		r->word_pending = false;
		return true;
	}
	skip_space(r);
	if (!starts_word(r->lexer->lookahead)) return false;
	size_t length = 0;
	bool capital = is_upper(r->lexer->lookahead);
	bool has_lower = false;
	while (continues_word(r->lexer->lookahead)) {
		has_lower = has_lower || is_lower(r->lexer->lookahead);
		if (length < WORD_SIZE - 1) r->word[length] = (char)r->lexer->lookahead;
		length++;
		r->lexer->advance(r->lexer, false);
	}
	r->word[length < WORD_SIZE ? length : WORD_SIZE - 1] = '\0';
	r->looks_like_type = (capital && (has_lower || length == 1)) ||
	                     contains(PRIMITIVE_TYPES, LENGTH(PRIMITIVE_TYPES), r->word);
	return true;
}

static bool read_name(Reader *r) {
	return read_word(r) && !contains(KEYWORDS, LENGTH(KEYWORDS), r->word);
}

static bool eat_mut(Reader *r) {
	if (!read_word(r)) return false;
	r->word_pending = strcmp(r->word, "mut") != 0;
	return !r->word_pending;
}

static Shape read_type(Reader *r);
static bool read_element_type(Reader *r);

static bool read_type_arguments(Reader *r) {
	if (!open(r, '[')) return false;
	do {
		if (read_type(r) != TYPE) return false;
	} while (eat(r, ',') && (r->type_syntax = true));
	return close(r, ']');
}

static bool read_named_type(Reader *r) {
	if (!read_name(r)) return false;
	if (strcmp(r->word, "map") == 0 && open(r, '[')) {
		r->type_syntax = true;
		return read_element_type(r) && close(r, ']') && read_element_type(r);
	}
	if (eat(r, '.') && !read_name(r)) return false;
	r->only_types = r->only_types && r->looks_like_type;
	return !at(r, '[') || read_type_arguments(r);
}

static bool read_base_type(Reader *r) {
	if (++r->types > MAX_TYPES) return false;
	if (!open(r, '[')) return read_named_type(r);
	r->type_syntax = true;
	return close(r, ']') && read_element_type(r);
}

static bool read_group(Reader *r) {
	return open(r, '(') && read_type(r) == TYPE && close(r, ')');
}

static bool read_optional_type(Reader *r) {
	if (!eat(r, '?')) return read_base_type(r);
	r->type_syntax = true;
	return at(r, '(') ? read_group(r) : read_base_type(r);
}

static bool read_element_type(Reader *r) {
	return at(r, '(') ? read_group(r) : read_optional_type(r);
}

// The `( … )` behind a return type: types make it a function type, names and a `{` a literal.
static Shape read_parameters(Reader *r) {
	if (!open(r, '(')) return NO_TYPE;
	bool empty = at(r, ')');
	bool named = false;
	while (!at(r, ')')) {
		eat_mut(r);
		if (read_type(r) != TYPE) return NO_TYPE;
		if (!at(r, ',') && !at(r, ')')) {
			if (!read_name(r)) return NO_TYPE;
			named = true;
		}
		if (!eat(r, ',')) break;
	}
	if (!close(r, ')')) return NO_TYPE;
	// the `{` stands on the line of the `)`
	while (is_blank(r->lexer->lookahead)) r->lexer->advance(r->lexer, false);
	if ((empty || named) && r->lexer->lookahead == '{') return FUNCTION_LITERAL;
	return named ? NO_TYPE : TYPE;
}

static Shape read_type(Reader *r) {
	if (!read_optional_type(r)) return NO_TYPE;
	// no `type_syntax`: `xs[a | b]` is an index, `f[int|Err]` has names of types on both sides
	if (eat(r, '|') && !read_base_type(r)) return NO_TYPE;
	Shape shape = TYPE;
	while (shape == TYPE && at(r, '(')) shape = read_parameters(r);
	return shape;
}

// Behind a type and a name, this makes them a parameter of a literal without return type.
static bool ends_parameter(Reader *r) { return at(r, ',') || at(r, ':') || at(r, '{'); }

static bool finish(TSLexer *lexer, enum Token token) {
	lexer->result_symbol = token;
	return true;
}

static bool scan_type(TSLexer *lexer, const bool *valid) {
	// limit: at the start of a statement a type ends with its line, also where the next line
	// starts with `.`; nobody breaks `io.IoErr e` there
	bool line_ends_count = valid[DECLARATION_START] || valid[NEWLINE];
	Reader reader = {.lexer = lexer, .depth = line_ends_count ? 0 : 1, .only_types = true};
	bool mutable = eat_mut(&reader);
	Shape shape = read_type(&reader);
	if (shape == FUNCTION_LITERAL && valid[FUNCTION_LITERAL_START]) {
		return finish(lexer, FUNCTION_LITERAL_START);
	}
	if (shape != TYPE) return false;
	// only a literal starts with `mut`
	if (mutable) {
		return valid[FUNCTION_LITERAL_START] && read_name(&reader) && ends_parameter(&reader) &&
		       finish(lexer, FUNCTION_LITERAL_START);
	}
	if (!read_name(&reader)) return false;
	if (valid[FUNCTION_LITERAL_START] && ends_parameter(&reader)) {
		return finish(lexer, FUNCTION_LITERAL_START);
	}
	return valid[DECLARATION_START] && finish(lexer, DECLARATION_START);
}

// `f[x]` alone can be an index or an instance: written like a type, `x` is one.
static bool scan_type_arguments(TSLexer *lexer) {
	Reader reader = {.lexer = lexer, .only_types = true};
	return read_type_arguments(&reader) && (reader.type_syntax || reader.only_types) &&
	       finish(lexer, TYPE_ARGUMENTS_START);
}

// At a line end: a next line that starts with `.` continues this one.
static bool scan_newline(TSLexer *lexer) {
	lexer->advance(lexer, false);
	lexer->mark_end(lexer);
	for (;;) {
		while (is_blank(lexer->lookahead) || lexer->lookahead == '\n') lexer->advance(lexer, false);
		if (lexer->lookahead != '/') break;
		skip_line(lexer);
	}
	return lexer->lookahead != '.' && finish(lexer, NEWLINE);
}

// The closing backtick is the first text of its line, and nothing or one of `.),` follows it.
static bool closes_raw_string(TSLexer *lexer) {
	while (lexer->lookahead == ' ' || lexer->lookahead == '\t') lexer->advance(lexer, false);
	if (lexer->lookahead != '`') return false;
	lexer->advance(lexer, false);
	lexer->mark_end(lexer);
	return lexer->eof(lexer) || (lexer->lookahead != 0 && strchr("\r\n.),", (int)lexer->lookahead));
}

static bool scan_raw_string(TSLexer *lexer) {
	lexer->advance(lexer, false);
	if (lexer->lookahead == '\r') lexer->advance(lexer, false);
	if (lexer->lookahead != '\n') return false;
	while (!lexer->eof(lexer)) {
		lexer->advance(lexer, false);
		if (closes_raw_string(lexer)) return finish(lexer, RAW_STRING);
		skip_line(lexer);
	}
	return false;
}

bool tree_sitter_dif_external_scanner_scan(void *payload, TSLexer *lexer, const bool *valid) {
	(void)payload;
	while (is_blank(lexer->lookahead)) lexer->advance(lexer, true);
	if (valid[NEWLINE] && lexer->lookahead == '\n') return scan_newline(lexer);
	if (valid[ERROR_RECOVERY]) return false;

	while (is_blank(lexer->lookahead) || lexer->lookahead == '\n') lexer->advance(lexer, true);
	lexer->mark_end(lexer);
	if (valid[RAW_STRING] && lexer->lookahead == '`') return scan_raw_string(lexer);
	if (valid[TYPE_ARGUMENTS_START] && lexer->lookahead == '[') return scan_type_arguments(lexer);
	if (valid[DECLARATION_START] || valid[FUNCTION_LITERAL_START]) return scan_type(lexer, valid);
	return false;
}

// Every answer depends on the text ahead only, so there is no state to keep.
void *tree_sitter_dif_external_scanner_create(void) { return NULL; }
void tree_sitter_dif_external_scanner_destroy(void *payload) { (void)payload; }
unsigned tree_sitter_dif_external_scanner_serialize(void *payload, char *buffer) {
	(void)payload;
	(void)buffer;
	return 0;
}
void tree_sitter_dif_external_scanner_deserialize(void *payload, const char *buffer,
                                                      unsigned length) {
	(void)payload;
	(void)buffer;
	(void)length;
}
