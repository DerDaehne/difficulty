// The C part of std.fs. The calls that rename go through this file first: another program can
// act in the moment before them, and a file system without `RENAME_NOREPLACE` can be played.
// `fchmod` too: it is where a test sees the file that is not finished.
#define syscall fake_syscall
#define linkat fake_linkat
#define rename fake_rename
#define unlink fake_unlink
#define fchmod fake_fchmod
#define fsync fake_fsync
#include "t.h"
#include <sys/stat.h>

#undef fchmod
int fchmod(int fd, mode_t mode);
int renameat2(int from_dir, const char *from, int to_dir, const char *to, unsigned flags);

static int renameat2_error, linkat_error, unlink_error; // what the system answers; 0: it acts
static const char *rival; // this file appears right before the next act
static struct stat before_fchmod, before_rename; // the file that becomes the new one
static int fsyncs_that_work = 99;
static bool drops_setuid;                        // fchmod leaves a bit out without an error

static dif_str view(const char *z) { return (dif_str){z, (int64_t)strlen(z), NULL}; }
static dif_str file_text(const char *path) {
    dif_str text = DIF_EMPTY;
    dif_ioerr e;
    CHECK(dif_io_read_file(view(path), &text, &e));
    return text;
}
static void put_file(const char *path, const char *text) {
    FILE *f = fopen(path, "wb");
    fputs(text, f);
    fclose(f);
}
static void rival_acts(void) {
    if (rival) put_file(rival, "rival");
    rival = NULL;
}
int fake_rename(const char *from, const char *to) {
    stat(from, &before_rename);
    rival_acts();
    return renameat(AT_FDCWD, from, AT_FDCWD, to);
}
int fake_fchmod(int fd, mode_t mode) {
    fstat(fd, &before_fchmod);
    return fchmod(fd, drops_setuid ? mode & ~(mode_t)S_ISUID : mode);
}
int fake_fsync(int fd) {
    (void)fd;
    return fsyncs_that_work-- > 0 ? 0 : (errno = ENOSPC, -1);
}
int fake_linkat(int from_dir, const char *from, int to_dir, const char *to, int flags) {
    (void)from_dir, (void)to_dir, (void)flags;
    rival_acts();
    if (linkat_error) return errno = linkat_error, -1;
    return link(from, to);
}
int fake_unlink(const char *path) {
    if (unlink_error && strcmp(path, "from") == 0) return errno = unlink_error, -1;
    return unlinkat(AT_FDCWD, path, 0);
}
#ifdef SYS_renameat2
long fake_syscall(long number, ...) {
    va_list args;
    va_start(args, number);
    int from_dir = va_arg(args, int);
    const char *from = va_arg(args, const char *);
    int to_dir = va_arg(args, int);
    const char *to = va_arg(args, const char *);
    unsigned flags = va_arg(args, unsigned);
    va_end(args);
    CHECK(number == SYS_renameat2);
    if (renameat2_error) return errno = renameat2_error, -1;
    rival_acts();
    return renameat2(from_dir, from, to_dir, to, flags);
}
#endif

static bool rename_fails(const char *from, const char *to, const char *path, const char *reason) {
    dif_ioerr e;
    if (dif_os_fs_rename(view(from), view(to), &e)) return false;
    bool right = e.kind == DIF_IO_OTHER && dif_eq(e.path, view(path)) && dif_eq(e.reason, view(reason));
    if (!right) fprintf(stderr, "%.*s: %.*s\n", (int)e.path.n, e.path.p, (int)e.reason.n, e.reason.p);
    dif_ioerr_dec(&e);
    return right;
}
static void check_file(const char *path, const char *want) {
    dif_str text = file_text(path);
    CHECK_STR(text, want);
    dif_str_dec(text);
}

static void test_rename(void) {
    dif_ioerr e;
    put_file("from", "from");
    CHECK(dif_os_fs_rename(DIF_S("from"), DIF_S("to"), &e));
    check_file("to", "from");
    CHECK(access("from", F_OK) != 0);
    // `to` is there
    put_file("from", "new");
    CHECK(rename_fails("from", "to", "to", "File exists"));
    CHECK(rename_fails("from", "from", "from", "File exists"));
    check_file("from", "new");
    check_file("to", "from");
    remove("to");
#ifndef DIF_RT_SHARED // the object calls the system itself
    rival = "to";
    CHECK(rename_fails("from", "to", "to", "File exists"));
    CHECK(rival == NULL);
    check_file("from", "new");
    check_file("to", "rival");
    remove("to");
#endif
    remove("from");
}

#ifndef DIF_RT_SHARED
static void test_rename_where_the_file_system_can_do_less(void) {
    linkat_error = EPERM;
    put_file("from", "from");
    CHECK(rename_fails("from", "to", "to", "the file system cannot rename without the risk of overwriting"));
    check_file("from", "from");
    CHECK(access("to", F_OK) != 0);
    linkat_error = 0;
    unlink_error = EBUSY;
    CHECK(rename_fails("from", "to", "to", "Device or resource busy"));
    check_file("from", "from");
    CHECK(access("to", F_OK) != 0);
    unlink_error = 0;
    remove("from");
    mkdir("from", 0700);
    CHECK(rename_fails("from", "to", "to",
                       "the folder would go into itself, or its file system cannot rename it without the risk of overwriting"));
    CHECK(access("from", F_OK) == 0 && access("to", F_OK) != 0);
    remove("from");
}
#endif

#ifndef DIF_RT_SHARED
static bool copy_fails(const char *reason) {
    dif_ioerr e;
    if (dif_os_file_copy(DIF_S("from"), DIF_S("to"), false, &e)) return false;
    bool right = e.kind == DIF_IO_OTHER && dif_eq(e.path, DIF_S("to")) && dif_eq(e.reason, view(reason));
    dif_ioerr_dec(&e);
    return right;
}
static void only_from_is_left(void) {
    dif_list *names = NULL;
    dif_ioerr e;
    CHECK(dif_os_fs_names(DIF_S("."), &names, &e) && dif_list_len(names) == 1);
    dif_list_dec(&dif_ty_str, names);
}
static void test_copy(void) {
    dif_ioerr e;
    put_file("from", "from");
    CHECK(dif_os_file_copy(DIF_S("from"), DIF_S("to"), false, &e));
    check_file("to", "from");
    remove("to");
    only_from_is_left();
    rival = "to"; // between the look at the target and the act
    CHECK(copy_fails("File exists; replace: true overwrites it"));
    CHECK(rival == NULL);
    check_file("to", "rival");
    remove("to");
    only_from_is_left();
    fsyncs_that_work = linkat_error ? 1 : 0; // also where the target is there from the start
    CHECK(copy_fails("No space left on device"));
    only_from_is_left();
    fsyncs_that_work = 99;
    remove("from");
}

static mode_t mode_of(struct stat st) { return st.st_mode & 07777; }

// the content is there only for the owner until the file has its mode, which it has before its name
static void test_mode_before_the_name(void) {
    dif_ioerr e;
    umask(0);
    for (int there = 0; there < 2; there++) {
        if (there) chmod("key", 0666);
        memset(&before_rename, 0, sizeof before_rename);
        CHECK(dif_os_file_write(DIF_S("key"), DIF_S("secret"), 0640, &e));
        CHECK(mode_of(before_fchmod) == 0600 && before_fchmod.st_size == 6);
        CHECK(mode_of(before_rename) == 0640 && before_rename.st_size == 6);
    }
    drops_setuid = true;
    CHECK(!dif_os_file_write(DIF_S("key"), DIF_S("new"), 04700, &e) && e.kind == DIF_IO_NOPERM);
    dif_ioerr_dec(&e);
    check_file("key", "secret");
    drops_setuid = false;
    remove("key");
}
#endif

static int next_fd(void) {
    int fd = open("/dev/null", O_RDONLY);
    close(fd);
    return fd;
}
// after an error the folder is closed and the names read before it are released
static void test_list_and_status(void) {
    int before = next_fd();
    dif_ioerr e;
    dif_list *got = NULL;
    mkdir("dir", 0700);
    put_file("dir/a", "123");
    CHECK(dif_os_fs_names(DIF_S("dir"), &got, &e) && dif_list_len(got) == 1);
    dif_list_dec(&dif_ty_str, got);
    CHECK(dif_os_fs_status(DIF_S("dir/a"), &got, &e) && dif_list_len(got) == 3);
    CHECK(((const int64_t *)dif_list_data(got))[1] == 3);
    dif_list_dec(&dif_ty_int, got);
    // the text of a path is released, that of one that is not UTF-8 too
    dif_str real = DIF_EMPTY;
    CHECK(dif_os_fs_real_path(DIF_S("dir/../dir/a"), &real, &e) && real.n > 6 && real.p[0] == '/');
    CHECK(memcmp(real.p + real.n - 6, "/dir/a", 6) == 0);
    dif_str_dec(real);
    put_file("dir/b", "");
    put_file("dir/c\xff", "");
    CHECK(!dif_os_fs_names(DIF_S("dir"), &got, &e) && e.kind == DIF_IO_INVALID_UTF8 && dif_eq(e.path, DIF_S("dir")));
    dif_ioerr_dec(&e);
    CHECK(!dif_os_fs_names(DIF_S("dir/a"), &got, &e) && e.kind == DIF_IO_OTHER);
    dif_ioerr_dec(&e);
    CHECK(next_fd() == before);
    CHECK(symlink("c\xff", "dir/odd") == 0);
    CHECK(!dif_os_fs_real_path(DIF_S("dir/odd"), &real, &e) && e.kind == DIF_IO_INVALID_UTF8);
    CHECK(dif_eq(e.path, DIF_S("dir/odd")));
    dif_ioerr_dec(&e);
    CHECK(!dif_os_fs_read_link(DIF_S("dir/odd"), &real, &e) && e.kind == DIF_IO_INVALID_UTF8);
    dif_ioerr_dec(&e);
    CHECK(!dif_os_fs_read_link(DIF_S("dir/a"), &real, &e) && e.kind == DIF_IO_OTHER);
    dif_ioerr_dec(&e);
    remove("dir/odd");
    remove("dir/a");
    remove("dir/b");
    remove("dir/c\xff");
    remove("dir");
}

int main(void) {
    char dir[512];
    const char *t = getenv("DIF_TEST_TMP");
    snprintf(dir, sizeof dir, "%s/fs-%d", t && *t ? t : "/tmp", (int)getpid());
    CHECK(mkdir(dir, 0700) == 0 && chdir(dir) == 0);
    test_rename();
    test_list_and_status();
#ifndef DIF_RT_SHARED
    test_mode_before_the_name();
    test_copy();
#ifdef SYS_renameat2
    renameat2_error = EINVAL;
    test_rename();
    test_rename_where_the_file_system_can_do_less();
    test_copy();
    linkat_error = EPERM;
    test_copy();
    linkat_error = 0;
    renameat2_error = ENOSYS;
    test_rename();
#endif
#endif
    CHECK(chdir("..") == 0 && rmdir(dir) == 0);
    T_DONE();
}
