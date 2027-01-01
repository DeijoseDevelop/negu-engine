#include <negu.h>

// El módulo es inmutable. Cada instalación pertenece a un solo contexto.
int check_c_clients(NeguEngine *engine, NeguModule *image, int compiler) {
    NeguContext *a = NULL, *b = NULL;
    NeguInstalledProgram pa, pb;
    NeguValue result;
    double number;
    int ok = negu_abi_version() == NEGU_ABI_VERSION && negu_abi_version() >= ((1u << 24) | (3u << 16)) &&
        negu_has_compiler() == compiler &&
        negu_context_new(engine, &a) == NEGU_OK && negu_context_new(engine, &b) == NEGU_OK &&
        negu_module_install(a, image, &pa) == NEGU_OK && negu_module_install(b, image, &pb) == NEGU_OK &&
        negu_program_invoke(b, pa, &result) == NEGU_ERR_INVALID_PROGRAM &&
        negu_program_invoke(a, pa, &result) == NEGU_OK &&
        negu_value_as_number(result, &number) == NEGU_OK && number == 42 &&
        negu_program_uninstall(a, pa) == NEGU_OK &&
        negu_program_invoke(b, pb, &result) == NEGU_OK &&
        negu_value_as_number(result, &number) == NEGU_OK && number == 42 &&
        negu_program_uninstall(b, pb) == NEGU_OK;
    if (ok) {
        NeguValue object = negu_value_undefined();
        NeguValue key = negu_value_undefined();
        NeguValue value = negu_value_undefined();
        double out = 0;
        ok = negu_object_new(a, &object) == NEGU_OK &&
            negu_value_string(a, "k", 1, &key) == NEGU_OK &&
            negu_object_set(a, object, key, negu_value_int32(42)) == NEGU_OK &&
            negu_object_get(a, object, key, &value) == NEGU_OK &&
            negu_value_as_number(value, &out) == NEGU_OK && out == 42;
    }
    if (b && negu_context_free(b) != NEGU_OK) ok = 0;
    if (a && negu_context_free(a) != NEGU_OK) ok = 0;
    return ok;
}
