; Of two patterns that fit the same node the later one wins.

(comment) @comment

; ---- words ----

[
	"const" "struct" "enum" "typedef" "test" "use" "as" "pub" "extern"
	"if" "else" "while" "for" "in" "switch" "case" "default"
	(break_statement) (continue_statement) "return" "defer" "try" "or"
	"mut" "void"
] @keyword

(self) @variable.builtin

[ (true) (false) ] @boolean

[ (none) "none" "some" "ok" "err" ] @constant.builtin

; ---- literals ----

(integer) @number
(float) @number.float

; the parts, not the whole string: the value in `{x}` is no text
[ (string_content) (raw_string) ] @string
(string "\"" @string)
(rune "'" @string)
(escape_sequence) @string.escape
(interpolation [ "{" "}" ] @punctuation.special)

; ---- operators ----

[
	"=" "+=" "-=" "*=" "/=" "%=" "&=" "|=" "^=" "<<=" ">>="
	"??" "||" "&&" "==" "!=" "<" "<=" ">" ">=" "|" "^" "&" "<<" ">>"
	"+" "-" "*" "/" "%" "!" "~" "?"
] @operator

; ---- names ----

; Where a value stands, a capitalised name is a constant, or the type before `.Variant`.
((identifier) @constant
	(#match? @constant "^[A-Z]"))

(module_identifier) @module
(primitive_type) @type.builtin
"map" @type.builtin
(type_identifier) @type
(variant_identifier) @constant.variant
(field_identifier) @property

(parameter name: (identifier) @variable.parameter)
(named_argument name: (identifier) @variable.parameter)

((field_expression field: (field_identifier) @constant.variant)
	(#match? @constant.variant "^[A-Z]"))

((field_expression
	value: (identifier) @type
	field: (field_identifier) @constant.variant)
	(#match? @type "^[A-Z]")
	(#match? @constant.variant "^[A-Z]"))

((field_expression
	value: (type_instance value: (identifier) @type)
	field: (field_identifier) @constant.variant)
	(#match? @constant.variant "^[A-Z]"))

; `geo.LIMIT`, `io.IoErr.NotFound`: a module in front
((field_expression
	value: (identifier) @module
	field: (field_identifier) @constant)
	(#match? @module "^[a-z_]")
	(#match? @constant "^[A-Z][A-Z0-9_]+$"))

((field_expression
	value: (identifier) @module
	field: (field_identifier) @type)
	(#match? @module "^[a-z_]")
	(#match? @type "^[A-Z]([A-Z0-9_]*[a-z]|$)"))

(struct_literal type: (field_expression
	value: (identifier) @module
	field: (field_identifier) @type))

((variant_pattern
	!module
	type: (type_identifier) @module
	name: (variant_identifier) @constant)
	(#match? @module "^[a-z_]"))

; ---- functions ----

(function_declaration name: (identifier) @function)
(extern_function name: (identifier) @function)
(method_declaration name: (identifier) @function.method)

(type_instance value: (identifier) @function
	(#match? @function "^[a-z_]"))
(type_instance value: (field_expression field: (field_identifier) @function
	(#match? @function "^[a-z_]")))

((call_expression function: (identifier) @function)
	(#match? @function "^[a-z_]"))
((call_expression function: (field_expression field: (field_identifier) @function.method))
	(#match? @function.method "^[a-z_]"))

((call_expression function: (identifier) @function.builtin)
	(#match? @function.builtin "^(print|range|repeat|expect|expect_panic|assert)$"))

; a conversion: `int(x)`
((call_expression function: (identifier) @type.builtin)
	(#match? @type.builtin "^(int|i8|i16|i32|u8|u16|u32|u64|f32|f64|bool|str|rune)$"))

; `c.size(n)`: a type of std.c
((call_expression function: (field_expression
	value: (identifier) @module
	field: (field_identifier) @type.builtin))
	(#eq? @module "c")
	(#match? @type.builtin "^(int|long|size)$"))
