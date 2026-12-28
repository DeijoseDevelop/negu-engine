/* Q1: observar permisos efectivos sin ejecutar instrucciones ni habilitar T2. */
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#else
#define _GNU_SOURCE
#include <stdint.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/personality.h>
#include <unistd.h>
#endif
#include <stdio.h>
#include <stdlib.h>

#ifdef _WIN32
static int permissions(void *page, DWORD expected) {
    MEMORY_BASIC_INFORMATION info;
    return VirtualQuery(page, &info, sizeof(info)) == sizeof(info)
        && info.State == MEM_COMMIT && info.Protect == expected;
}

static int check_page(void) {
    SYSTEM_INFO system_info;
    DWORD previous;
    GetSystemInfo(&system_info);
    SIZE_T size = system_info.dwPageSize;
    void *page = VirtualAlloc(NULL, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    if (!page) return 0;
    int ok = permissions(page, PAGE_READWRITE)
        && VirtualProtect(page, size, PAGE_EXECUTE_READ, &previous)
        && previous == PAGE_READWRITE
        && FlushInstructionCache(GetCurrentProcess(), page, size)
        && permissions(page, PAGE_EXECUTE_READ);
    return VirtualFree(page, 0, MEM_RELEASE) && ok;
}
#elif defined(__linux__)
static int permissions(void *page, const char *expected) {
    FILE *maps = fopen("/proc/self/maps", "r");
    if (!maps) return 0;
    char line[1024], mode[5];
    unsigned long start, end;
    int ok = 0;
    while (fgets(line, sizeof(line), maps)) {
        if (sscanf(line, "%lx-%lx %4s", &start, &end, mode) == 3
            && start <= (uintptr_t)page && (uintptr_t)page < end) {
            ok = strcmp(mode, expected) == 0;
            break;
        }
    }
    fclose(maps);
    return ok;
}

static int check_page(void) {
    int flags = personality(0xffffffffUL);
    long size = sysconf(_SC_PAGESIZE);
    if (flags < 0 || (flags & READ_IMPLIES_EXEC) || size <= 0) return 0;
    char *page = mmap(NULL, (size_t)size, PROT_READ | PROT_WRITE,
                      MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (page == MAP_FAILED) return 0;
    int ok = permissions(page, "rw-p")
        && mprotect(page, (size_t)size, PROT_READ | PROT_EXEC) == 0;
    if (ok) {
        __builtin___clear_cache(page, page + size);
        ok = permissions(page, "r-xp");
    }
    return munmap(page, (size_t)size) == 0 && ok;
}
#else
#error Destino sin prueba de permisos
#endif

int main(void) {
    for (int i = 0; i < 128; ++i) {
        if (!check_page()) {
            fprintf(stderr, "No se pudo verificar W^X en el ciclo %d\n", i + 1);
            return EXIT_FAILURE;
        }
    }
    puts("W^X: 128 ciclos RW -> RX -> liberación, sin ejecutar código");
    return EXIT_SUCCESS;
}
