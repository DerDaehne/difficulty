" Vim syntax file for difficulty (.dif)
if exists("b:current_syntax")
  finish
endif

syn sync fromstart

syn keyword difKeyword const struct enum if else while for in break continue return
syn keyword difKeyword switch case default try or mut pub test extern void self defer
syn keyword difKeyword use nextgroup=difUsePath skipwhite
syn keyword difBoolean true false
syn keyword difConstant none some ok err
syn keyword difType int i8 i16 i32 u8 u16 u32 u64 f32 f64 bool str rune map
syn keyword difBuiltin print range repeat assert assert_panic

" Simple rules instead of a parser: a name before `(` is a function, a capitalised
" name is a type, after `Type.` a variant, in capitals only a constant.
" Of two matches at the same place the later line wins.
syn match difDot "\." nextgroup=difMethod,difFieldName
syn match difMethod contained "[a-z_]\w*\ze("
syn match difFieldName contained "[a-z_]\w*\>(\@!"
syn match difOperator "[?!]\ze\s*[A-Za-z_\[]\|\S\@1<=|\ze[A-Za-z_\[]"

syn match difFunction "\<[a-z_]\w*\ze("
syn match difFunction "\<[a-z_]\w*\ze\[\%(ordered \)\=\u\w*\%(, \%(ordered \)\=\u\w*\)*\](" 
syn match difParameter "\%(\<for\s\+\S\+\s\+\)\@<!\%(\%(\<\%(int\|i8\|i16\|i32\|u8\|u16\|u32\|u64\|f32\|f64\|bool\|str\|rune\)\|\<\u\w*\|\<c\.\%(long\|size\)\|[\])]\)\s\+\)\@<=[a-z_]\w*\ze\s*[,):{]"
syn match difField "\%([{,]\s*\|^\s*\)\@<=[a-z_]\w*\ze\s*:"
syn match difModule "\<[a-z_]\w*\ze\.\u"
" `c.int n`, `c.size(n)`: the types of std.c
syn match difModule "\<c\ze\.\%(int\|long\|size\)\%((\|]\|\s\+\h\)" nextgroup=difType
syn match difType contained "\.\%(int\|long\|size\)"hs=s+1
syn match difType "\<\u\w*\>"
syn match difConst "\<\u[A-Z0-9_]\+\>"
syn match difVariant "\%(\<\u\w*\.\)\@<=\u\w*"

" `use net.http as h`
syn match difUsePath contained "[A-Za-z0-9_. ]*" contains=difAs,difModuleName
syn match difModuleName contained "\h\w*"
syn keyword difAs contained as

" Numbers (spec 1.4)
syn match difNumber "\<\d[0-9_]*\%(ns\|us\|ms\|s\|min\|h\|d\)\=\>"
syn match difNumber "\<0x\x[0-9a-fA-F_]*\>"
syn match difNumber "\<0o\o[0-7_]*\>"
syn match difNumber "\<0b[01][01_]*\>"
syn match difFloat "\<\d[0-9_]*\.\d[0-9_]*\%([eE][+-]\=\d[0-9_]*\)\=\>"
syn match difFloat "\<\d[0-9_]*[eE][+-]\=\d[0-9_]*\>"

" Strings, runes and raw strings
syn match difEscape contained "\\[ntr\\\"'{}0]\|\\u{\x\+}"
syn region difInterp contained matchgroup=difInterpDelim start="{" end="}" contains=TOP oneline
syn region difInterpBraces transparent contained containedin=difInterp,difInterpBraces start="{" end="}" contains=TOP oneline
syn region difString start=+"+ skip=+\\.+ end=+"+ oneline contains=difEscape,difInterp
syn match difString "'\%(\\u{\x\+}\|\\.\|[^\\']\)'" contains=difEscape
syn match difString "`[^`]*`"
" a raw string closes with a backtick that starts its line
syn region difString start=+`$+ end=+^\s*`\ze\%([.),]\|\s*$\)+

" Comments
syn keyword difTodo contained TODO FIXME XXX
syn match difComment "//.*$" contains=difTodo

hi def link difKeyword Keyword
hi def link difAs Keyword
hi def link difBoolean Boolean
hi def link difConstant Constant
hi def link difConst Constant
hi def link difType Type
hi def link difVariant Constant
hi def link difFunction Function
hi def link difMethod Function
hi def link difBuiltin Special
hi def link difModule Include
hi def link difModuleName Include
hi def link difField Identifier
hi def link difFieldName Identifier
hi def link difParameter Identifier
hi def link difOperator Operator
hi def link difNumber Number
hi def link difFloat Float
hi def link difString String
hi def link difEscape SpecialChar
hi def link difInterpDelim Delimiter
hi def link difComment Comment
hi def link difTodo Todo

let b:current_syntax = "dif"
