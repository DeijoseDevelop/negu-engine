// Resolver primero la versión evita enlazar incondicionalmente símbolos de 1.2.
#include "negu.h"
#include <dlfcn.h>
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    void *lib = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    if (!lib) return 2;
    uint32_t (*version)(void) = (uint32_t (*)(void))dlsym(lib, "negu_abi_version");
    if (!version) return 2;
    uint32_t abi = version();
    int supported = (abi >> 24) == 1 && abi >= NEGU_ABI_VERSION;
    printf("ABI %08x, compatible=%d\n", abi, supported);
    int valid = !strcmp(argv[2], "legacy") ? abi == 0x01010000 && !supported :
        supported && dlsym(lib, "negu_module_install") && dlsym(lib, "negu_program_invoke");
    dlclose(lib);
    return !valid;
}
