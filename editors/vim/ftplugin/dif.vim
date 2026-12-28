setlocal commentstring=//\ %s
setlocal comments=://
setlocal tabstop=4 shiftwidth=4 noexpandtab

" `gq` runs `dif fmt` over the whole file: a part of a file is mostly no program on its own.
" With 'formatprg' a syntax error would replace the text with the messages.
setlocal formatexpr=DifFormat()

if exists('*DifFormat')
  finish
endif

function DifFormat() abort
  " typed text that grows too long is wrapped by Vim itself
  if mode() =~# '[iR]'
    return 1
  endif
  let old = getline(1, '$')
  " `dif fmt -` looks for modules below the working folder
  let new = systemlist('cd ' . shellescape(expand('%:p:h')) . ' && dif fmt -', old)
  if v:shell_error
    echohl ErrorMsg
    echomsg get(new, 0, 'dif fmt failed')
    echohl None
  elseif new !=# old
    let view = winsaveview()
    call setline(1, new)
    silent! call deletebufline('%', len(new) + 1, '$')
    call winrestview(view)
  endif
endfunction
