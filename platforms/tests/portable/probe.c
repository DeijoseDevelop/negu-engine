// Resolver primero la versión evita enlazar incondicionalmente símbolos de 1.3.
#include "negu.h"
#include <dlfcn.h>
#include <stdio.h>
#include <string.h>

static int has(void *lib, const char *name) { return dlsym(lib, name) != NULL; }

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    void *lib = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    if (!lib) return 2;
    uint32_t (*version)(void) = (uint32_t (*)(void))dlsym(lib, "negu_abi_version");
    if (!version) return 2;
    uint32_t abi = version();
    int supported = (abi >> 24) == 1 && abi >= NEGU_ABI_VERSION;
    printf("ABI %08x, compatible=%d\n", abi, supported);
    int valid = 0;
    if (!strcmp(argv[2], "legacy")) {
        valid = abi == 0x01010000 && !supported && !has(lib, "negu_module_install");
    } else if (!strcmp(argv[2], "legacy12")) {
        valid = abi == 0x01020000 && !supported && has(lib, "negu_module_install") &&
            has(lib, "negu_program_invoke") && !has(lib, "negu_object_get") &&
            !has(lib, "negu_ref_new") && !has(lib, "negu_host_object_new");
    } else if (!strcmp(argv[2], "current")) {
        valid = supported && has(lib, "negu_module_install") &&
            has(lib, "negu_object_new") && has(lib, "negu_object_get") &&
            has(lib, "negu_object_set") && has(lib, "negu_object_keys") &&
            has(lib, "negu_array_new") && has(lib, "negu_array_push") &&
            has(lib, "negu_function_new") && has(lib, "negu_construct") &&
            has(lib, "negu_ref_new") && has(lib, "negu_ref_get") &&
            has(lib, "negu_ref_free") && has(lib, "negu_arraybuffer_new") &&
            has(lib, "negu_typedarray_info") && has(lib, "negu_host_object_new") &&
            has(lib, "negu_host_object_get_data") && has(lib, "negu_host_object_type");
    }
    dlclose(lib);
    return !valid;
}
