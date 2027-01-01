// The runtime as one object file: what a program compiled with DIF_RT_SHARED links (see dif_rt.h).
// build.rs compiles it into `dif`. The program answers for the names declared here; a function that
// uses them must be DIF_OWN_* or `static`, otherwise the object needs them and no program links.
#if defined(DIF_RT_KEPT) && defined(__TINYC__)
#error "gcc and clang cannot link an object of tcc into their programs; tcc can link theirs"
#endif
#define _XOPEN_SOURCE 700
#define DIF_RT_OBJECT
#define DIF_ASSERT_VALUES
extern const char *const dif_file;
extern _Noreturn void dif_exit_of_the_program(int code);
#define DIF_EXIT dif_exit_of_the_program
#include "dif_rt.h"
