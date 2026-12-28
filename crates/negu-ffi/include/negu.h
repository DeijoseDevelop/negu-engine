/*
 * negu.h — ABI C estable de Negu Engine (`libnegu`).
 *
 * Política de versionado (`ADR-0017`, SemVer de ABI independiente del crate):
 *   - MAJOR: rompe compatibilidad binaria, layout de structs o firma existente.
 *   - MINOR: añade símbolos nuevos o campos al final de structs versionados
 *            mediante `struct_size` manteniendo compatibilidad hacia atrás.
 *   - PATCH: corrige errores sin alterar ABI ni firmas.
 *
 * Invariantes de seguridad:
 *   - `NeguValue` transporta `Compact64` (IEEE 754 NaN-boxing con handles
 *     indexados de 32 bits): jamás expone direcciones físicas del heap.
 *   - `NeguEngine*`, `NeguModule*` y `NeguInterruptHandle*` son compartibles
 *     entre hilos (conteo de referencia atómico / inmutabilidad).
 *   - `NeguContext*` tiene afinidad estricta con el hilo que lo creó; usarlo o
 *     liberarlo desde otro hilo devuelve `NEGU_ERR_WRONG_THREAD`.
 *   - Toda función captura pánicos de Rust en la frontera (`NEGU_ERR_PANIC`).
 */

#ifndef NEGU_H
#define NEGU_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#if defined(NEGU_STATIC)
#  define NEGU_API
#elif defined(_WIN32)
#  if defined(NEGU_BUILDING_DLL)
#    define NEGU_API __declspec(dllexport)
#  else
#    define NEGU_API __declspec(dllimport)
#  endif
#elif defined(__GNUC__) && __GNUC__ >= 4
#  define NEGU_API __attribute__((visibility("default")))
#else
#  define NEGU_API
#endif

#define NEGU_ABI_VERSION_MAJOR 1u
#define NEGU_ABI_VERSION_MINOR 2u
#define NEGU_ABI_VERSION_PATCH 0u
#define NEGU_ABI_VERSION                                                       \
    ((NEGU_ABI_VERSION_MAJOR << 24) | (NEGU_ABI_VERSION_MINOR << 16) |         \
     NEGU_ABI_VERSION_PATCH)

typedef struct NeguEngine NeguEngine;
typedef struct NeguContext NeguContext;
typedef struct NeguModule NeguModule;
typedef struct NeguInterruptHandle NeguInterruptHandle;

/* Valor ECMAScript en formato Compact64. Nunca contiene punteros físicos. */
typedef struct NeguValue {
    uint64_t bits;
} NeguValue;

typedef enum NeguValueKind {
    NEGU_VAL_UNDEFINED = 0,
    NEGU_VAL_NULL = 1,
    NEGU_VAL_BOOL = 2,
    NEGU_VAL_NUMBER = 3,
    NEGU_VAL_STRING = 4,
    NEGU_VAL_OBJECT = 5,
    NEGU_VAL_SYMBOL = 6,
    NEGU_VAL_BIGINT = 7,
    NEGU_VAL_INVALID = 255
} NeguValueKind;

#define NEGU_TIER_T0 0u
#define NEGU_TIER_T1 1u

typedef enum NeguStatus {
    NEGU_OK = 0,
    NEGU_ERR_INVALID_ARG = 1,
    NEGU_ERR_WRONG_THREAD = 2,
    NEGU_ERR_SYNTAX = 3,
    NEGU_ERR_VERIFY = 4,
    NEGU_ERR_EXCEPTION = 5,
    NEGU_ERR_OOM = 6,
    NEGU_ERR_BUDGET_EXCEEDED = 7,
    NEGU_ERR_STACK_OVERFLOW = 8,
    NEGU_ERR_INTERRUPTED = 9,
    NEGU_ERR_JOB_QUEUE_FULL = 10,
    NEGU_ERR_MODULE_LIMIT = 11,
    NEGU_ERR_COMPILER_DISABLED = 12,
    NEGU_ERR_TYPE = 13,
    NEGU_ERR_REENTRANT_FREE = 14,
    NEGU_ERR_NON_RESUMABLE = 15,
    NEGU_ERR_INVALID_PROGRAM = 16,
    NEGU_ERR_PANIC = 255
} NeguStatus;

#define NEGU_PROFILE_NANO 0u
#define NEGU_PROFILE_CORE 1u
#define NEGU_PROFILE_FULL 2u
#define NEGU_PROFILE_PERFORMANCE 3u

#define NEGU_FIXED_HEAP_DYNAMIC_ONLY 0u
#define NEGU_FIXED_HEAP_HANDLES_ONLY 1u
#define NEGU_FIXED_HEAP_FULL_BUFFER 2u

#define NEGU_ERROR_KIND_NONE 0u
#define NEGU_ERROR_KIND_SYNTAX 1u
#define NEGU_ERROR_KIND_VERIFY 2u
#define NEGU_ERROR_KIND_EXCEPTION 3u
#define NEGU_ERROR_KIND_RESOURCE 4u
#define NEGU_ERROR_KIND_INTERRUPTED 5u
#define NEGU_ERROR_KIND_NON_RESUMABLE 6u
#define NEGU_ERROR_KIND_INVALID_PROGRAM 7u
#define NEGU_ERROR_KIND_INVALID_ARG 8u
#define NEGU_ERROR_KIND_TYPE 9u
#define NEGU_ERROR_KIND_PANIC 255u

/* Buffer propiedad del llamador; liberar siempre con `negu_free_buffer`.
 * Los buffers de texto UTF-8 garantizan `data[len] == '\0'` y `cap >= len + 1`.
 */
typedef struct NeguBuffer {
    uint8_t *data;
    size_t len;
    size_t cap;
} NeguBuffer;

/* Configuración extensible del motor. Inicializar con `negu_config_default()`.
 * ABI 1.1.0 añade `execution_tier`, `reserved2` e `ic_budget_bytes` al final;
 * los llamadores ABI 1.0.0 siguen siendo aceptados vía `struct_size`. */
typedef struct NeguEngineConfig {
    uint32_t struct_size;
    uint32_t reserved;
    size_t instruction_budget;
    size_t heap_limit_bytes;
    size_t stack_limit;
    size_t max_jobs;
    size_t max_modules;
    uint32_t execution_tier;
    uint32_t reserved2;
    size_t ic_budget_bytes;
} NeguEngineConfig;

/* Estadísticas del heap de un contexto. Establecer `struct_size = sizeof(...)`. */
typedef struct NeguHeapStats {
    uint32_t struct_size;
    uint32_t reserved;
    size_t allocated_bytes;
    size_t peak_bytes;
    size_t live_objects;
    size_t live_strings;
    uint64_t collections;
    uint64_t bytes_reclaimed;
    size_t handle_capacity;
    size_t free_handles;
} NeguHeapStats;

/* ABI 1.2.0: capacidades compiladas del artefacto `libnegu`.
 * Establecer `struct_size = sizeof(NeguCompiledCapabilities)`. */
typedef struct NeguCompiledCapabilities {
    uint32_t struct_size;
    uint32_t abi_version;
    uint32_t default_profile;
    uint32_t fixed_heap_status;
    bool has_compiler;
    bool has_nano;
    bool has_full;
    bool has_debug;
    bool has_intl;
    bool has_fixed_handles;
    bool has_aot_hooks;
    bool has_t1;
    bool has_jit;
    uint8_t reserved[7];
} NeguCompiledCapabilities;

/* ABI 1.2.0: capacidades efectivas y presupuestos de un `NeguContext`.
 * Establecer `struct_size = sizeof(NeguContextCapabilities)`. */
typedef struct NeguContextCapabilities {
    uint32_t struct_size;
    uint32_t profile;
    uint32_t execution_tier;
    uint32_t fixed_heap_status;
    bool modern_stdlib;
    bool has_compiler_eval;
    bool has_modules;
    bool has_intl;
    bool has_debug_hook;
    bool has_observer;
    bool has_clock;
    bool has_random;
    size_t instruction_budget;
    size_t last_budget_left;
    size_t ic_budget_bytes;
    size_t heap_limit_bytes;
    size_t stack_limit;
    size_t max_jobs;
    size_t max_modules;
    size_t installed_programs;
} NeguContextCapabilities;

/* ABI 1.2.0: handle generacional por valor de un programa instalado.
 * Nunca expone direcciones físicas y queda invalidado al desinstalar o destruir. */
typedef struct NeguInstalledProgram {
    uint64_t context_id;
    uint32_t slot;
    uint32_t generation;
} NeguInstalledProgram;

/* ABI 1.2.0: detalle estructurado del último error del contexto.
 * Establecer `struct_size = sizeof(NeguErrorInfo)` y liberar `message` con
 * `negu_free_buffer`. */
typedef struct NeguErrorInfo {
    uint32_t struct_size;
    uint32_t status;
    uint32_t kind;
    uint32_t resumable;
    NeguBuffer message;
} NeguErrorInfo;

/* Callback nativo invocado desde JS. Puede reentrar en `ctx` (p. ej. `negu_call`,
 * `negu_gc_collect`), pero nunca liberar `ctx` mientras se ejecuta. */
typedef NeguStatus (*NeguNativeFn)(
    NeguContext *ctx,
    NeguValue this_val,
    const NeguValue *args,
    size_t argc,
    void *user_data,
    NeguValue *out_result);

/* Finalizador opcional ejecutado una sola vez al liberar el `NeguContext`. */
typedef void (*NeguFinalizerFn)(void *user_data);

/* --- Versión e introspección --- */
NEGU_API uint32_t negu_abi_version(void);
NEGU_API const char *negu_version_string(void);
NEGU_API bool negu_has_compiler(void);
NEGU_API bool negu_has_intl(void);

/* --- Motor --- */
NEGU_API NeguEngineConfig negu_config_default(void);
NEGU_API NeguStatus negu_engine_new(const NeguEngineConfig *config, NeguEngine **out_engine);
NEGU_API void negu_engine_free(NeguEngine *engine);

/* --- Compilación y módulos compartibles entre hilos --- */
NEGU_API NeguStatus negu_compile_nbc(
    const NeguEngine *engine,
    const char *source,
    size_t source_len,
    bool strip_debug,
    NeguBuffer *out_nbc);
NEGU_API NeguStatus negu_module_load_nbc(
    const NeguEngine *engine,
    const uint8_t *bytes,
    size_t len,
    NeguModule **out_module);
NEGU_API NeguStatus negu_module_disassemble(const NeguModule *module, NeguBuffer *out_text);
NEGU_API NeguModule *negu_module_clone(const NeguModule *module);
NEGU_API void negu_module_free(NeguModule *module);

/* --- Contextos aislados (afinidad estricta de hilo) --- */
NEGU_API NeguStatus negu_context_new(const NeguEngine *engine, NeguContext **out_ctx);
NEGU_API NeguStatus negu_context_free(NeguContext *ctx);
NEGU_API NeguStatus negu_context_last_error(const NeguContext *ctx, NeguBuffer *out_text);
NEGU_API NeguStatus negu_context_heap_stats(const NeguContext *ctx, NeguHeapStats *out_stats);
NEGU_API NeguStatus negu_gc_collect(NeguContext *ctx, size_t *out_reclaimed_bytes);

/* --- Ejecución, callbacks nativos y cola de jobs --- */
NEGU_API NeguStatus negu_eval(
    NeguContext *ctx,
    const char *source,
    size_t source_len,
    NeguValue *out_result);
NEGU_API NeguStatus negu_run_module(
    NeguContext *ctx,
    const NeguModule *module,
    NeguValue *out_result);
NEGU_API NeguStatus negu_call(
    NeguContext *ctx,
    NeguValue callee,
    NeguValue this_val,
    const NeguValue *args,
    size_t argc,
    NeguValue *out_result);
NEGU_API NeguStatus negu_register_native(
    NeguContext *ctx,
    const char *name,
    uint8_t arity,
    NeguNativeFn callback,
    void *user_data,
    NeguFinalizerFn finalizer);
NEGU_API NeguStatus negu_enqueue_job(
    NeguContext *ctx,
    NeguValue callee,
    NeguValue this_val,
    const NeguValue *args,
    size_t argc);
NEGU_API NeguStatus negu_poll_jobs(
    NeguContext *ctx,
    size_t max_jobs,
    size_t *out_executed);
NEGU_API NeguStatus negu_pending_jobs(const NeguContext *ctx, size_t *out_pending);

/* --- Cancelación asíncrona thread-safe --- */
NEGU_API NeguStatus negu_interrupt_handle_new(
    const NeguContext *ctx,
    NeguInterruptHandle **out_handle);
NEGU_API void negu_interrupt(const NeguInterruptHandle *handle);
NEGU_API void negu_interrupt_clear(const NeguInterruptHandle *handle);
NEGU_API bool negu_is_interrupted(const NeguInterruptHandle *handle);
NEGU_API void negu_interrupt_handle_free(NeguInterruptHandle *handle);

/* --- Globales y raíces explícitas --- */
NEGU_API NeguStatus negu_global_get(
    const NeguContext *ctx,
    const char *name,
    NeguValue *out_value);
NEGU_API NeguStatus negu_global_set(
    NeguContext *ctx,
    const char *name,
    NeguValue value);
NEGU_API NeguStatus negu_root_scope_open(NeguContext *ctx, size_t *out_scope);
NEGU_API NeguStatus negu_root_push(NeguContext *ctx, NeguValue value);
NEGU_API NeguStatus negu_root_scope_close(NeguContext *ctx, size_t scope);

/* --- Constructores e inspectores de NeguValue --- */
NEGU_API NeguValue negu_value_undefined(void);
NEGU_API NeguValue negu_value_null(void);
NEGU_API NeguValue negu_value_bool(bool value);
NEGU_API NeguValue negu_value_int32(int32_t value);
NEGU_API NeguValue negu_value_number(double value);
NEGU_API NeguStatus negu_value_string(
    NeguContext *ctx,
    const char *utf8,
    size_t len,
    NeguValue *out_value);
NEGU_API NeguValueKind negu_value_kind(NeguValue value);
NEGU_API NeguStatus negu_value_as_bool(NeguValue value, bool *out_bool);
NEGU_API NeguStatus negu_value_as_number(NeguValue value, double *out_number);
NEGU_API NeguStatus negu_value_to_string(
    const NeguContext *ctx,
    NeguValue value,
    NeguBuffer *out_text);

/* --- Liberación de memoria propiedad de Negu --- */
NEGU_API void negu_free_buffer(NeguBuffer buffer);

/* --- ABI 1.2.0: capacidades, programas instalados y errores estructurados --- */
NEGU_API NeguStatus negu_compiled_capabilities(NeguCompiledCapabilities *out_caps);
NEGU_API NeguStatus negu_context_capabilities(
    const NeguContext *ctx,
    NeguContextCapabilities *out_caps);
NEGU_API NeguStatus negu_module_ref_count(const NeguModule *module, size_t *out_refs);
NEGU_API NeguStatus negu_module_install(
    NeguContext *ctx,
    const NeguModule *module,
    NeguInstalledProgram *out_program);
NEGU_API NeguStatus negu_program_invoke(
    NeguContext *ctx,
    NeguInstalledProgram program,
    NeguValue *out_result);
NEGU_API NeguStatus negu_program_uninstall(
    NeguContext *ctx,
    NeguInstalledProgram program);
NEGU_API NeguStatus negu_context_last_error_info(
    const NeguContext *ctx,
    NeguErrorInfo *out_info);
NEGU_API NeguStatus negu_context_clear_error(NeguContext *ctx);

#ifdef __cplusplus
}
#endif

#endif /* NEGU_H */
