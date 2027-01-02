" Vim indent file for difficulty (.dif): one tab per open bracket, `case` at the level of `switch`.
if exists("b:did_indent")
  finish
endif
let b:did_indent = 1

setlocal indentexpr=DifIndent()
setlocal indentkeys=0{,0},0),0],0.,!^F,o,O,=case,=default

if exists("*DifIndent")
  finish
endif

function! s:InString(line) abort
  return synIDattr(synID(a:line, 1, 0), "name") ==# "difString"
endfunction

let s:rune = '''\%(\\u{\x\+}\|\\.\|[^''\\]\)'''
" a value in a string holds strings and braces of its own, here up to three levels deep
let s:value = '{\%(\\.\|[^{}\\]\)*}'
for s:level in range(3)
  let s:value = '{\%(\\.\|[^{}\\]\|' . s:value . '\)*}'
endfor
let s:string = '"\%(\\.\|' . s:value . '\|[^"\\]\)*"'

" the line without its strings and comment, so that their brackets do not count
function! s:Code(line) abort
  let text = substitute(getline(a:line), s:rune, '', 'g')
  return substitute(substitute(text, s:string, '', 'g'), '\s*//.*$', '', '')
endfunction

function! s:Previous(line) abort
  let previous = prevnonblank(a:line - 1)
  while previous > 1 && (s:InString(previous) || s:Code(previous) =~# '^\s*$')
    let previous = prevnonblank(previous - 1)
  endwhile
  return previous
endfunction

" whether the line goes on the statement of the line before (spec 1.3)
function! s:Continues(line) abort
  return s:Code(a:line) =~# '^\s*\.' || s:Code(s:Previous(a:line)) =~# '\%([-+*/%&|^<>=]\|??\)$'
endfunction

" the line that starts the statement ending on `line`
function! s:Start(line) abort
  let start = a:line
  let unmatched = 0
  while start > 0
    for bracket in reverse(split(substitute(s:Code(start), '[^()\[\]{}]', '', 'g'), '\zs'))
      if bracket =~# '[)\]}]'
        let unmatched += 1
      elseif unmatched > 0
        let unmatched -= 1
      endif
    endfor
    if unmatched == 0 && !s:Continues(start)
      break
    endif
    let start = s:Previous(start)
  endwhile
  return max([start, 1])
endfunction

function! DifIndent() abort
  if s:InString(v:lnum)
    return -1
  endif
  let previous = s:Previous(v:lnum)
  if previous == 0
    return 0
  endif
  if getline(v:lnum) !~# '^\s*[)\]}]' && s:Continues(v:lnum)
    return indent(previous) + (s:Continues(previous) ? 0 : shiftwidth())
  endif
  let start = s:Start(previous)
  let width = indent(start)
  let closes = getline(v:lnum) =~# '^\s*\%([)\]}]\|case\>\|default\>\)'
  " a line that leaves a bracket open, or a case label
  if s:Code(previous) =~# '\%([{(\[]\|^\s*\%(case\|default\)\>.*:\)$'
    let width += shiftwidth()
  elseif s:Code(start) =~# '^\s*\%(case\|default\)\>'
    " behind a case with its body on the line, the next one stands at the same level
    let closes = 0
  endif
  if closes
    let width -= shiftwidth()
  endif
  return max([width, 0])
endfunction
