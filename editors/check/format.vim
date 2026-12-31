" vim -Nu NONE -i NONE -es -S editors/check/format.vim
" nvim -u NONE -i NONE --headless -S editors/check/format.vim
" `gq` runs `dif fmt` of target/debug over the file and keeps a text with a syntax error.
let s:root = fnamemodify(expand('<sfile>:p'), ':h:h:h')
let $PATH = s:root . '/target/debug:' . $PATH
let &runtimepath = s:root . '/editors/vim,' . &runtimepath
filetype plugin on

let s:failed = []
let s:checked = 0

function! s:Check(name, lines, keys, want) abort
  enew!
  setlocal filetype=dif
  call setline(1, a:lines)
  let s:said = execute('normal! ' . a:keys)
  let s:checked += 1
  if getline(1, '$') !=# a:want
    call add(s:failed, a:name . ': ' . string(getline(1, '$')))
  endif
endfunction

let s:messy = ['void main() {', 'int x=1', '    if x>0 {', 'print( x )', '}', '}']
let s:tidy = ['void main() {', "\tint x = 1", "\tif x > 0: print(x)", '}']
call s:Check('gq over the file', s:messy, 'gggqG', s:tidy)
call s:Check('gq on one line takes the whole file', s:messy, '2Ggqq', s:tidy)

let s:broken = ['void main() {', 'int x=', '}']
call s:Check('a syntax error keeps the text', s:broken, 'gggqG', s:broken)
if s:said !~# 'error\[S1\]\|dif fmt failed'
  call add(s:failed, 'a syntax error is not reported: ' . string(s:said))
endif

" the folder of the file, not the working folder, is where its modules are
let s:dir = tempname() . ' with space'
call mkdir(s:dir)
call writefile(['pub struct P {', "\tint x", "\tint y", '}'], s:dir . '/geo.dif')
call writefile(['use geo', '', 'void main() {', "\tprint(geo.P{y: 2, x: 1})", '}'], s:dir . '/main.dif')
execute 'edit! ' . fnameescape(s:dir . '/main.dif')
normal! gggqG
let s:checked += 1
if getline(3) !=# 'void main(): print(geo.P{x: 1, y: 2})'
  call add(s:failed, 'modules of the file: ' . string(getline(1, '$')))
endif
call delete(s:dir, 'rf')

call writefile(s:failed + [printf('format: %d texts checked, %d wrong', s:checked, len(s:failed))],
      \ '/dev/stdout')
if empty(s:failed) | qall! | else | cquit | endif
