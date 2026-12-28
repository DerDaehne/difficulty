/// <reference types="tree-sitter-cli/dsl" />
// The grammar of docs/spec.md. It accepts more than the compiler does: it tells the parts of
// a program apart, `dif check` finds the mistakes.
// @ts-check

const PREC = {
	coalesce: 1,
	or: 2,
	and: 3,
	compare: 4,
	bit_or: 5,
	bit_xor: 6,
	bit_and: 7,
	shift: 8,
	add: 9,
	multiply: 10,
	sign: 11,
};

const BINARY_OPERATORS = [
	[prec.right, PREC.coalesce, "??"],
	[prec.left, PREC.or, "||"],
	[prec.left, PREC.and, "&&"],
	[prec.left, PREC.compare, choice("==", "!=", "<", "<=", ">", ">=")],
	[prec.left, PREC.bit_or, "|"],
	[prec.left, PREC.bit_xor, "^"],
	[prec.left, PREC.bit_and, "&"],
	[prec.left, PREC.shift, choice("<<", ">>")],
	[prec.left, PREC.add, choice("+", "-")],
	[prec.left, PREC.multiply, choice("*", "/", "%")],
];

const ASSIGNMENT_OPERATORS = [
	"=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=",
];

const PRIMITIVE_TYPES = [
	"int", "i8", "i16", "i32", "u8", "u16", "u32", "u64", "f32", "f64", "bool", "str", "rune",
];

const comma_separated = (rule) => seq(rule, repeat(seq(",", rule)), optional(","));

const lines = ($, rule) => seq(rule, repeat(seq($._newline, rule)), optional($._newline));

const module_name = ($) => alias($.identifier, $.module_identifier);
const type_name = ($) => alias($.identifier, $.type_identifier);
const field_name = ($) => alias($.identifier, $.field_identifier);
const variant_name = ($) => alias($.identifier, $.variant_identifier);

const binary = (operand) =>
	choice(
		...BINARY_OPERATORS.map(([associate, level, operator]) =>
			associate(
				level,
				seq(field("left", operand), field("operator", operator), field("right", operand)),
			),
		),
	);

const unary = (operand) =>
	prec(PREC.sign, seq(field("operator", choice("-", "!", "~")), field("operand", operand)));

const attempt = (operand) =>
	prec.right(seq("try", field("value", operand), optional(seq("or", field("error", operand)))));

const call = ($, callee) => seq(field("function", callee), field("arguments", $.arguments));

const index = ($, value) => seq(field("value", value), "[", field("index", $._expression), "]");

const member = ($, value) => seq(field("value", value), ".", field("field", field_name($)));

const instance = ($, value) =>
	seq(field("value", value), $._type_arguments_start, field("type_arguments", $.type_arguments));

module.exports = grammar({
	name: "dif",

	word: ($) => $.identifier,

	// See src/scanner.c for what each of them looks at.
	externals: ($) => [
		$._newline,
		$._declaration_start,
		$._function_literal_start,
		$._type_arguments_start,
		$.raw_string,
		$._error_recovery,
	],

	extras: ($) => [/\s/, $.comment],

	rules: {
		source_file: ($) => optional(lines($, $._top_level)),

		_top_level: ($) => seq(optional("pub"), $._declaration),

		_declaration: ($) =>
			choice(
				$.use_declaration,
				$.const_declaration,
				$.typedef_declaration,
				$.struct_declaration,
				$.enum_declaration,
				$.function_declaration,
				$.method_declaration,
				$.test_declaration,
				$.extern_declaration,
			),

		// ---- declarations ----

		use_declaration: ($) =>
			seq(
				"use",
				field("path", $.module_path),
				optional(seq("as", field("alias", module_name($)))),
			),

		module_path: ($) => seq(module_name($), repeat(seq(".", module_name($)))),

		const_declaration: ($) =>
			seq(
				"const",
				field("type", $._type),
				field("name", $.identifier),
				"=",
				field("value", $._expression),
			),

		typedef_declaration: ($) => seq("typedef", field("type", $._type), field("name", type_name($))),

		struct_declaration: ($) =>
			seq(
				"struct",
				field("name", type_name($)),
				field("type_parameters", optional($.type_parameters)),
				"{",
				optional(lines($, $.field_declaration)),
				"}",
			),

		field_declaration: ($) =>
			seq(
				field("type", $._type),
				field("name", field_name($)),
				optional(seq("=", field("default_value", $._expression))),
			),

		enum_declaration: ($) =>
			seq(
				"enum",
				field("name", type_name($)),
				field("type_parameters", optional($.type_parameters)),
				"{",
				optional(
					seq(
						$.variant_declaration,
						repeat(seq(choice(",", $._newline), $.variant_declaration)),
						optional(choice(",", $._newline)),
					),
				),
				"}",
			),

		variant_declaration: ($) =>
			seq(
				field("name", variant_name($)),
				optional(seq("(", comma_separated($.parameter), ")")),
			),

		function_declaration: ($) =>
			seq(
				field("return_type", $._type),
				field("name", $.identifier),
				field("type_parameters", optional($.type_parameters)),
				field("parameters", $.parameters),
				field("body", $.block),
			),

		method_declaration: ($) =>
			seq(
				field("return_type", $._type),
				field("receiver", type_name($)),
				field("type_parameters", optional($.type_parameters)),
				".",
				field("name", $.identifier),
				field("parameters", $.parameters),
				field("body", $.block),
			),

		test_declaration: ($) => seq("test", field("name", $.string), field("body", $.block)),

		extern_declaration: ($) =>
			seq(
				"extern",
				field("header", $.string),
				"{",
				optional(lines($, $.extern_function)),
				"}",
			),

		extern_function: ($) =>
			seq(
				field("return_type", $._type),
				field("name", $.identifier),
				field("parameters", $.parameters),
			),

		type_parameters: ($) => seq("[", comma_separated($.type_parameter), "]"),

		type_parameter: ($) =>
			seq(field("constraint", optional($.identifier)), field("name", type_name($))),

		parameters: ($) =>
			seq("(", optional(comma_separated(choice($.self_parameter, $.parameter))), ")"),

		self_parameter: ($) => seq("mut", $.self),

		parameter: ($) => seq(optional("mut"), field("type", $._type), field("name", $.identifier)),

		// ---- types ----

		_type: ($) => choice($._base_type, $.optional_type, $.result_type, $.function_type),

		_base_type: ($) =>
			choice("void", $.primitive_type, $.list_type, $.map_type, $._named_type, $.generic_type),

		primitive_type: () => choice(...PRIMITIVE_TYPES),

		_named_type: ($) => choice(type_name($), $.qualified_type),

		// `c.int` is the only one with a word in the place of the name
		qualified_type: ($) =>
			seq(
				field("module", module_name($)),
				".",
				field("name", choice(type_name($), alias("int", $.type_identifier))),
			),

		generic_type: ($) =>
			seq(field("name", $._named_type), field("type_arguments", $.type_arguments)),

		type_arguments: ($) => seq("[", comma_separated($._type), "]"),

		list_type: ($) => seq("[", "]", field("element", $._element_type)),

		map_type: ($) =>
			seq("map", "[", field("key", $._element_type), "]", field("value", $._element_type)),

		_element_type: ($) => choice($._base_type, $.optional_type, $.parenthesized_type),

		parenthesized_type: ($) => seq("(", $._type, ")"),

		optional_type: ($) => seq("?", choice($._base_type, $.parenthesized_type)),

		result_type: ($) =>
			seq(field("value", choice($._base_type, $.optional_type)), "!", field("error", $._base_type)),

		function_type: ($) =>
			seq(field("return_type", $._type), field("parameters", $.parameter_types)),

		parameter_types: ($) =>
			seq("(", optional(comma_separated(seq(optional("mut"), $._type))), ")"),

		// ---- statements ----

		block: ($) => seq("{", optional($._statements), "}"),

		_statements: ($) => lines($, $._statement),

		_statement: ($) =>
			choice(
				$.variable_declaration,
				$.const_declaration,
				$.assignment,
				$.if_statement,
				$.while_statement,
				$.for_statement,
				$.switch_statement,
				$.break_statement,
				$.continue_statement,
				$.return_statement,
				$.defer_statement,
				$.expression_statement,
			),

		variable_declaration: ($) =>
			seq(
				$._declaration_start,
				field("type", $._type),
				field("name", $.identifier),
				"=",
				field("value", $._expression),
			),

		assignment: ($) =>
			seq(
				field("left", $._postfix),
				field("operator", choice(...ASSIGNMENT_OPERATORS)),
				field("right", $._expression),
			),

		// At the start of a line `if` is a statement; its last branch may still be a value.
		if_statement: ($) =>
			prec(
				1,
				seq(
					"if",
					field("condition", $._header_expression),
					field("consequence", $.block),
					optional(seq("else", field("alternative", choice($.if_statement, $.block)))),
				),
			),

		while_statement: ($) =>
			seq("while", field("condition", $._header_expression), field("body", $.block)),

		for_statement: ($) =>
			seq(
				"for",
				$.loop_variable,
				optional(seq(",", $.loop_variable)),
				"in",
				field("iterable", $._header_expression),
				field("body", $.block),
			),

		loop_variable: ($) => seq(field("type", $._type), field("name", $.identifier)),

		switch_statement: ($) =>
			seq(
				"switch",
				field("subject", $._header_expression),
				"{",
				repeat($.switch_case),
				optional($.switch_default),
				"}",
			),

		switch_case: ($) => seq("case", comma_separated($._pattern), ":", optional($._statements)),

		switch_default: ($) => seq("default", ":", optional($._statements)),

		break_statement: () => "break",

		continue_statement: () => "continue",

		return_statement: ($) => seq("return", optional($._expression)),

		// A call, or `_ = f()`.
		defer_statement: ($) => seq("defer", choice($._expression, $.assignment)),

		// A call, or the value of a branch of `if`.
		expression_statement: ($) => $._expression,

		// ---- patterns ----

		_pattern: ($) =>
			choice(
				$.negative_integer,
				$.integer,
				$.string,
				$.rune,
				$.identifier,
				$.variant_pattern,
				$.result_pattern,
			),

		negative_integer: ($) => seq("-", $.integer),

		variant_pattern: ($) =>
			seq(
				optional(seq(field("module", module_name($)), ".")),
				field("type", type_name($)),
				".",
				field("name", variant_name($)),
				optional($.bindings),
			),

		result_pattern: ($) => choice("none", seq(choice("ok", "err", "some"), optional($.bindings))),

		bindings: ($) => seq("(", optional(comma_separated($.binding)), ")"),

		binding: ($) => field("name", $.identifier),

		// ---- expressions ----

		_expression: ($) =>
			choice($._postfix, $.unary_expression, $.binary_expression, $.try_expression),

		_postfix: ($) =>
			choice(
				$._atom,
				$.call_expression,
				$.index_expression,
				$.field_expression,
				$.type_instance,
				$.struct_literal,
				$.map_literal,
				$.function_literal,
				$.if_expression,
			),

		// The first `{` of a header starts its body, so what begins with one or ends in one
		// needs parentheses there: the same expressions without those four.
		_header_expression: ($) =>
			choice(
				$._header_postfix,
				alias($._header_unary, $.unary_expression),
				alias($._header_binary, $.binary_expression),
				alias($._header_try, $.try_expression),
			),

		_header_postfix: ($) =>
			choice(
				$._atom,
				alias($._header_call, $.call_expression),
				alias($._header_index, $.index_expression),
				alias($._header_field, $.field_expression),
				alias($._header_instance, $.type_instance),
			),

		_atom: ($) =>
			choice(
				$.integer,
				$.float,
				$.string,
				$.raw_string,
				$.rune,
				$.true,
				$.false,
				$.none,
				$.self,
				$.identifier,
				$.wrapped_value,
				$.list_literal,
				$.parenthesized_expression,
			),

		binary_expression: ($) => binary($._expression),
		_header_binary: ($) => binary($._header_expression),

		unary_expression: ($) => unary($._expression),
		_header_unary: ($) => unary($._header_expression),

		try_expression: ($) => attempt($._postfix),
		_header_try: ($) => attempt($._header_postfix),

		call_expression: ($) => call($, $._postfix),
		_header_call: ($) => call($, $._header_postfix),

		index_expression: ($) => index($, $._postfix),
		_header_index: ($) => index($, $._header_postfix),

		field_expression: ($) => member($, $._postfix),
		_header_field: ($) => member($, $._header_postfix),

		type_instance: ($) => instance($, $._postfix),
		_header_instance: ($) => instance($, $._header_postfix),

		arguments: ($) => seq("(", optional(comma_separated(choice($._expression, $.mut_argument))), ")"),

		mut_argument: ($) => seq("mut", $._expression),

		parenthesized_expression: ($) => seq("(", $._expression, ")"),

		wrapped_value: ($) => seq(choice("some", "ok", "err"), "(", $._expression, ")"),

		list_literal: ($) => seq("[", optional(comma_separated($._expression)), "]"),

		struct_literal: ($) =>
			seq(
				field("type", choice(type_name($), $.field_expression)),
				"{",
				optional(comma_separated($.field_initializer)),
				"}",
			),

		field_initializer: ($) =>
			seq(field("name", field_name($)), ":", field("value", $._expression)),

		map_literal: ($) => seq("{", optional(comma_separated($.map_entry)), "}"),

		map_entry: ($) => seq(field("key", $._expression), ":", field("value", $._expression)),

		function_literal: ($) =>
			seq(
				$._function_literal_start,
				field("return_type", $._type),
				field("parameters", alias($._literal_parameters, $.parameters)),
				field("body", $.block),
			),

		_literal_parameters: ($) => seq("(", optional(comma_separated($.parameter)), ")"),

		if_expression: ($) =>
			seq(
				"if",
				field("condition", $._header_expression),
				field("consequence", $.block),
				"else",
				field("alternative", choice($.if_expression, $.block)),
			),

		// ---- words and literals ----

		identifier: () => /[A-Za-z_][A-Za-z0-9_]*/,

		self: () => "self",
		true: () => "true",
		false: () => "false",
		none: () => "none",

		integer: () => /0|[1-9][0-9_]*|0x[0-9a-fA-F][0-9a-fA-F_]*|0b[01][01_]*/,

		float: () =>
			/[0-9][0-9_]*\.[0-9][0-9_]*([eE][+-]?[0-9]+)?|(0|[1-9][0-9_]*)[eE][+-]?[0-9]+/,

		string: ($) =>
			seq(
				'"',
				repeat(choice($.string_content, $.escape_sequence, $.interpolation)),
				token.immediate('"'),
			),

		// before `comment`: `//` in a string is text
		string_content: () => token.immediate(prec(1, /[^"\\{}\n]+/)),

		interpolation: ($) => seq(token.immediate("{"), $._expression, "}"),

		rune: ($) =>
			seq(
				"'",
				choice(alias(token.immediate(/[^'\\\n]/), $.string_content), $.escape_sequence),
				token.immediate("'"),
			),

		escape_sequence: () => token.immediate(/\\([ntr\\"'{}0]|u\{[0-9a-fA-F]+\})/),

		comment: () => /\/\/[^\n]*/,
	},
});
