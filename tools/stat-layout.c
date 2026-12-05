/* Print the EABI layout of struct stat64 so the Rust side can read st_mtime
 * without guessing. ARM 32-bit has several incompatible "stat" layouts
 * (legacy stat, stat64, and the kernel's compat one); getting the offset wrong
 * yields a plausible-looking but wrong year, which is worse than no time at all.
 *
 * Built and run by tools/stat-layout.sh.
 */
#include <stddef.h>
#include <stdio.h>
#include <sys/stat.h>

int main(void) {
    printf("sizeof(struct stat64) = %zu\n", sizeof(struct stat64));
    printf("offsetof(st_mtime)    = %zu\n", offsetof(struct stat64, st_mtime));
    printf("offsetof(st_size)     = %zu\n", offsetof(struct stat64, st_size));
    return 0;
}
