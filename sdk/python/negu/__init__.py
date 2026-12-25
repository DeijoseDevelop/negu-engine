"""SDK oficial Python 3 para Negu Engine sobre la ABI C `libnegu` v1.1.0 (`ctypes`).

Sin dependencias externas: usa exclusivamente la biblioteca estándar de Python.
"""

from __future__ import annotations

import ctypes
import os
import sys
from enum import IntEnum
from pathlib import Path
from typing import Callable, List, Optional, Sequence


class ValueKind(IntEnum):
    UNDEFINED = 0
    NULL = 1
    BOOL = 2
    NUMBER = 3
    STRING = 4
    OBJECT = 5
    SYMBOL = 6
    BIGINT = 7
    INVALID = 255


class Status(IntEnum):
    OK = 0
    INVALID_ARG = 1
    WRONG_THREAD = 2
    SYNTAX = 3
    VERIFY = 4
    EXCEPTION = 5
    OOM = 6
    BUDGET_EXCEEDED = 7
    STACK_OVERFLOW = 8
    INTERRUPTED = 9
    JOB_QUEUE_FULL = 10
    MODULE_LIMIT = 11
    COMPILER_DISABLED = 12
    TYPE = 13
    REENTRANT_FREE = 14
    PANIC = 255


class ExecutionTier(IntEnum):
    T0 = 0
    T1 = 1


class NeguError(RuntimeError):
    def __init__(self, status: Status, message: str = "") -> None:
        self.status = Status(status)
        super().__init__(message or f"Negu Engine error: {self.status.name}")


class _NeguValue(ctypes.Structure):
    _fields_ = [("bits", ctypes.c_uint64)]


class _NeguBuffer(ctypes.Structure):
    _fields_ = [
        ("data", ctypes.c_void_p),
        ("len", ctypes.c_size_t),
        ("cap", ctypes.c_size_t),
    ]


class _NeguEngineConfig(ctypes.Structure):
    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("instruction_budget", ctypes.c_size_t),
        ("heap_limit_bytes", ctypes.c_size_t),
        ("stack_limit", ctypes.c_size_t),
        ("max_jobs", ctypes.c_size_t),
        ("max_modules", ctypes.c_size_t),
        ("execution_tier", ctypes.c_uint32),
        ("reserved2", ctypes.c_uint32),
        ("ic_budget_bytes", ctypes.c_size_t),
    ]


class _NeguHeapStats(ctypes.Structure):
    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("allocated_bytes", ctypes.c_size_t),
        ("peak_bytes", ctypes.c_size_t),
        ("live_objects", ctypes.c_size_t),
        ("live_strings", ctypes.c_size_t),
        ("collections", ctypes.c_uint64),
        ("bytes_reclaimed", ctypes.c_uint64),
        ("handle_capacity", ctypes.c_size_t),
        ("free_handles", ctypes.c_size_t),
    ]


_NATIVE_FN_TYPE = ctypes.CFUNCTYPE(
    ctypes.c_int,
    ctypes.c_void_p,
    _NeguValue,
    ctypes.POINTER(_NeguValue),
    ctypes.c_size_t,
    ctypes.c_void_p,
    ctypes.POINTER(_NeguValue),
)

_FINALIZER_FN_TYPE = ctypes.CFUNCTYPE(None, ctypes.c_void_p)


def _discover_lib_path() -> str:
    env_path = os.environ.get("NEGU_LIB_PATH")
    if env_path:
        return env_path
    if sys.platform == "win32":
        names = ("negu.dll",)
    elif sys.platform == "darwin":
        names = ("libnegu.dylib",)
    else:
        names = ("libnegu.so",)

    here = Path(__file__).resolve()
    for parent in here.parents:
        for profile in ("release", "debug", "release-size", "release-fast"):
            for name in names:
                cand = parent / "target" / profile / name
                if cand.is_file():
                    return str(cand)
    raise FileNotFoundError(
        "No se encontró libnegu; define NEGU_LIB_PATH o compila `cargo build --release -p negu-ffi`."
    )


def _load_library(path: Optional[str] = None) -> ctypes.CDLL:
    lib = ctypes.CDLL(path or _discover_lib_path())

    lib.negu_abi_version.restype = ctypes.c_uint32
    lib.negu_version_string.restype = ctypes.c_char_p
    lib.negu_has_compiler.restype = ctypes.c_bool
    lib.negu_has_intl.restype = ctypes.c_bool

    lib.negu_config_default.restype = _NeguEngineConfig
    lib.negu_engine_new.argtypes = [
        ctypes.POINTER(_NeguEngineConfig),
        ctypes.POINTER(ctypes.c_void_p),
    ]
    lib.negu_engine_new.restype = ctypes.c_int
    lib.negu_engine_free.argtypes = [ctypes.c_void_p]

    lib.negu_compile_nbc.argtypes = [
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.c_bool,
        ctypes.POINTER(_NeguBuffer),
    ]
    lib.negu_compile_nbc.restype = ctypes.c_int
    lib.negu_module_load_nbc.argtypes = [
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.POINTER(ctypes.c_void_p),
    ]
    lib.negu_module_load_nbc.restype = ctypes.c_int
    lib.negu_module_disassemble.argtypes = [ctypes.c_void_p, ctypes.POINTER(_NeguBuffer)]
    lib.negu_module_disassemble.restype = ctypes.c_int
    lib.negu_module_clone.argtypes = [ctypes.c_void_p]
    lib.negu_module_clone.restype = ctypes.c_void_p
    lib.negu_module_free.argtypes = [ctypes.c_void_p]

    lib.negu_context_new.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p)]
    lib.negu_context_new.restype = ctypes.c_int
    lib.negu_context_free.argtypes = [ctypes.c_void_p]
    lib.negu_context_free.restype = ctypes.c_int
    lib.negu_context_last_error.argtypes = [ctypes.c_void_p, ctypes.POINTER(_NeguBuffer)]
    lib.negu_context_last_error.restype = ctypes.c_int
    lib.negu_context_heap_stats.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(_NeguHeapStats),
    ]
    lib.negu_context_heap_stats.restype = ctypes.c_int
    lib.negu_gc_collect.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_size_t)]
    lib.negu_gc_collect.restype = ctypes.c_int

    lib.negu_eval.argtypes = [
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.POINTER(_NeguValue),
    ]
    lib.negu_eval.restype = ctypes.c_int
    lib.negu_run_module.argtypes = [
        ctypes.c_void_p,
        ctypes.c_void_p,
        ctypes.POINTER(_NeguValue),
    ]
    lib.negu_run_module.restype = ctypes.c_int
    lib.negu_call.argtypes = [
        ctypes.c_void_p,
        _NeguValue,
        _NeguValue,
        ctypes.POINTER(_NeguValue),
        ctypes.c_size_t,
        ctypes.POINTER(_NeguValue),
    ]
    lib.negu_call.restype = ctypes.c_int
    lib.negu_register_native.argtypes = [
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_uint8,
        _NATIVE_FN_TYPE,
        ctypes.c_void_p,
        _FINALIZER_FN_TYPE,
    ]
    lib.negu_register_native.restype = ctypes.c_int
    lib.negu_poll_jobs.argtypes = [
        ctypes.c_void_p,
        ctypes.c_size_t,
        ctypes.POINTER(ctypes.c_size_t),
    ]
    lib.negu_poll_jobs.restype = ctypes.c_int
    lib.negu_pending_jobs.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_size_t)]
    lib.negu_pending_jobs.restype = ctypes.c_int

    lib.negu_interrupt_handle_new.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ctypes.c_void_p),
    ]
    lib.negu_interrupt_handle_new.restype = ctypes.c_int
    lib.negu_interrupt.argtypes = [ctypes.c_void_p]
    lib.negu_interrupt_clear.argtypes = [ctypes.c_void_p]
    lib.negu_is_interrupted.argtypes = [ctypes.c_void_p]
    lib.negu_is_interrupted.restype = ctypes.c_bool
    lib.negu_interrupt_handle_free.argtypes = [ctypes.c_void_p]

    lib.negu_global_get.argtypes = [
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.POINTER(_NeguValue),
    ]
    lib.negu_global_get.restype = ctypes.c_int
    lib.negu_global_set.argtypes = [ctypes.c_void_p, ctypes.c_char_p, _NeguValue]
    lib.negu_global_set.restype = ctypes.c_int

    lib.negu_value_undefined.restype = _NeguValue
    lib.negu_value_null.restype = _NeguValue
    lib.negu_value_bool.argtypes = [ctypes.c_bool]
    lib.negu_value_bool.restype = _NeguValue
    lib.negu_value_int32.argtypes = [ctypes.c_int32]
    lib.negu_value_int32.restype = _NeguValue
    lib.negu_value_number.argtypes = [ctypes.c_double]
    lib.negu_value_number.restype = _NeguValue
    lib.negu_value_string.argtypes = [
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.POINTER(_NeguValue),
    ]
    lib.negu_value_string.restype = ctypes.c_int
    lib.negu_value_kind.argtypes = [_NeguValue]
    lib.negu_value_kind.restype = ctypes.c_int
    lib.negu_value_as_bool.argtypes = [_NeguValue, ctypes.POINTER(ctypes.c_bool)]
    lib.negu_value_as_bool.restype = ctypes.c_int
    lib.negu_value_as_number.argtypes = [_NeguValue, ctypes.POINTER(ctypes.c_double)]
    lib.negu_value_as_number.restype = ctypes.c_int
    lib.negu_value_to_string.argtypes = [
        ctypes.c_void_p,
        _NeguValue,
        ctypes.POINTER(_NeguBuffer),
    ]
    lib.negu_value_to_string.restype = ctypes.c_int

    lib.negu_free_buffer.argtypes = [_NeguBuffer]
    return lib


def _consume_buffer(lib: ctypes.CDLL, buf: _NeguBuffer) -> bytes:
    try:
        if not buf.data:
            return b""
        return ctypes.string_at(buf.data, buf.len)
    finally:
        lib.negu_free_buffer(buf)


def _check_status(
    lib: ctypes.CDLL, status: int, ctx_ptr: Optional[int] = None
) -> None:
    if status == Status.OK:
        return
    msg = ""
    if ctx_ptr:
        buf = _NeguBuffer()
        if lib.negu_context_last_error(ctx_ptr, ctypes.byref(buf)) == Status.OK:
            msg = _consume_buffer(lib, buf).decode("utf-8", errors="replace")
    raise NeguError(Status(status), msg)


class Value:
    def __init__(self, lib: ctypes.CDLL, raw: _NeguValue) -> None:
        self._lib = lib
        self._raw = raw

    @property
    def raw(self) -> _NeguValue:
        return self._raw

    @property
    def kind(self) -> ValueKind:
        return ValueKind(self._lib.negu_value_kind(self._raw))

    def as_bool(self) -> bool:
        out = ctypes.c_bool()
        _check_status(self._lib, self._lib.negu_value_as_bool(self._raw, ctypes.byref(out)))
        return bool(out.value)

    def as_number(self) -> float:
        out = ctypes.c_double()
        _check_status(
            self._lib, self._lib.negu_value_as_number(self._raw, ctypes.byref(out))
        )
        return float(out.value)


class Module:
    def __init__(self, lib: ctypes.CDLL, ptr: int) -> None:
        self._lib = lib
        self._ptr: Optional[int] = ptr

    def close(self) -> None:
        if self._ptr is not None:
            self._lib.negu_module_free(self._ptr)
            self._ptr = None

    def __del__(self) -> None:
        self.close()

    def __enter__(self) -> "Module":
        return self

    def __exit__(self, *_: object) -> None:
        self.close()

    def disassemble(self) -> str:
        buf = _NeguBuffer()
        _check_status(self._lib, self._lib.negu_module_disassemble(self._ptr, ctypes.byref(buf)))
        return _consume_buffer(self._lib, buf).decode("utf-8")


class InterruptHandle:
    def __init__(self, lib: ctypes.CDLL, ptr: int) -> None:
        self._lib = lib
        self._ptr: Optional[int] = ptr

    def interrupt(self) -> None:
        if self._ptr is not None:
            self._lib.negu_interrupt(self._ptr)

    def clear(self) -> None:
        if self._ptr is not None:
            self._lib.negu_interrupt_clear(self._ptr)

    def is_interrupted(self) -> bool:
        return self._ptr is not None and bool(self._lib.negu_is_interrupted(self._ptr))

    def close(self) -> None:
        if self._ptr is not None:
            self._lib.negu_interrupt_handle_free(self._ptr)
            self._ptr = None

    def __del__(self) -> None:
        self.close()


class Engine:
    def __init__(
        self,
        *,
        lib_path: Optional[str] = None,
        instruction_budget: Optional[int] = None,
        heap_limit_bytes: Optional[int] = None,
        stack_limit: Optional[int] = None,
        max_jobs: Optional[int] = None,
        max_modules: Optional[int] = None,
        execution_tier: ExecutionTier = ExecutionTier.T1,
        ic_budget_bytes: Optional[int] = None,
    ) -> None:
        self._lib = _load_library(lib_path)
        cfg = self._lib.negu_config_default()
        if instruction_budget is not None:
            cfg.instruction_budget = instruction_budget
        if heap_limit_bytes is not None:
            cfg.heap_limit_bytes = heap_limit_bytes
        if stack_limit is not None:
            cfg.stack_limit = stack_limit
        if max_jobs is not None:
            cfg.max_jobs = max_jobs
        if max_modules is not None:
            cfg.max_modules = max_modules
        cfg.execution_tier = int(execution_tier)
        if ic_budget_bytes is not None:
            cfg.ic_budget_bytes = ic_budget_bytes

        ptr = ctypes.c_void_p()
        _check_status(self._lib, self._lib.negu_engine_new(ctypes.byref(cfg), ctypes.byref(ptr)))
        self._ptr: Optional[int] = ptr.value

    def abi_version(self) -> int:
        return int(self._lib.negu_abi_version())

    def version_string(self) -> str:
        return self._lib.negu_version_string().decode("utf-8")

    def has_compiler(self) -> bool:
        return bool(self._lib.negu_has_compiler())

    def has_intl(self) -> bool:
        return bool(self._lib.negu_has_intl())

    def compile_nbc(self, source: str, *, strip_debug: bool = False) -> bytes:
        raw = source.encode("utf-8")
        buf = _NeguBuffer()
        _check_status(
            self._lib,
            self._lib.negu_compile_nbc(self._ptr, raw, len(raw), strip_debug, ctypes.byref(buf)),
        )
        return _consume_buffer(self._lib, buf)

    def load_nbc(self, data: bytes) -> Module:
        mod = ctypes.c_void_p()
        _check_status(
            self._lib,
            self._lib.negu_module_load_nbc(self._ptr, data, len(data), ctypes.byref(mod)),
        )
        assert mod.value is not None
        return Module(self._lib, mod.value)

    def create_context(self) -> "Context":
        ctx = ctypes.c_void_p()
        _check_status(self._lib, self._lib.negu_context_new(self._ptr, ctypes.byref(ctx)))
        assert ctx.value is not None
        return Context(self._lib, ctx.value)

    def close(self) -> None:
        if self._ptr is not None:
            self._lib.negu_engine_free(self._ptr)
            self._ptr = None

    def __del__(self) -> None:
        self.close()

    def __enter__(self) -> "Engine":
        return self

    def __exit__(self, *_: object) -> None:
        self.close()


class Context:
    def __init__(self, lib: ctypes.CDLL, ptr: int) -> None:
        self._lib = lib
        self._ptr: Optional[int] = ptr
        self._callbacks: List[object] = []

    def eval(self, source: str) -> Value:
        raw = source.encode("utf-8")
        out = _NeguValue()
        _check_status(
            self._lib,
            self._lib.negu_eval(self._ptr, raw, len(raw), ctypes.byref(out)),
            self._ptr,
        )
        return Value(self._lib, out)

    def run_module(self, module: Module) -> Value:
        out = _NeguValue()
        _check_status(
            self._lib,
            self._lib.negu_run_module(self._ptr, module._ptr, ctypes.byref(out)),
            self._ptr,
        )
        return Value(self._lib, out)

    def to_string(self, value: Value) -> str:
        buf = _NeguBuffer()
        _check_status(
            self._lib,
            self._lib.negu_value_to_string(self._ptr, value.raw, ctypes.byref(buf)),
            self._ptr,
        )
        return _consume_buffer(self._lib, buf).decode("utf-8")

    def number(self, n: float) -> Value:
        return Value(self._lib, self._lib.negu_value_number(float(n)))

    def undefined(self) -> Value:
        return Value(self._lib, self._lib.negu_value_undefined())

    def string(self, s: str) -> Value:
        raw = s.encode("utf-8")
        out = _NeguValue()
        _check_status(
            self._lib,
            self._lib.negu_value_string(self._ptr, raw, len(raw), ctypes.byref(out)),
            self._ptr,
        )
        return Value(self._lib, out)

    def global_get(self, name: str) -> Value:
        out = _NeguValue()
        _check_status(
            self._lib,
            self._lib.negu_global_get(self._ptr, name.encode("utf-8"), ctypes.byref(out)),
            self._ptr,
        )
        return Value(self._lib, out)

    def global_set(self, name: str, value: Value) -> None:
        _check_status(
            self._lib,
            self._lib.negu_global_set(self._ptr, name.encode("utf-8"), value.raw),
            self._ptr,
        )

    def poll_jobs(self, max_jobs: int = 1000) -> int:
        executed = ctypes.c_size_t()
        _check_status(
            self._lib,
            self._lib.negu_poll_jobs(self._ptr, max_jobs, ctypes.byref(executed)),
            self._ptr,
        )
        return int(executed.value)

    def pending_jobs(self) -> int:
        pending = ctypes.c_size_t()
        _check_status(
            self._lib,
            self._lib.negu_pending_jobs(self._ptr, ctypes.byref(pending)),
            self._ptr,
        )
        return int(pending.value)

    def register_native(
        self,
        name: str,
        arity: int,
        callback: Callable[["Context", Value, Sequence[Value]], Optional[Value]],
    ) -> None:
        def trampoline(
            ctx_ptr: int,
            this_raw: _NeguValue,
            args_ptr: object,
            argc: int,
            _user_data: object,
            out_ptr: object,
        ) -> int:
            try:
                args = [
                    Value(self._lib, args_ptr[i])  # type: ignore[index]
                    for i in range(argc)
                ]
                res = callback(self, Value(self._lib, this_raw), args)
                out = res.raw if res is not None else self._lib.negu_value_undefined()
                ctypes.cast(out_ptr, ctypes.POINTER(_NeguValue))[0] = out
                return Status.OK
            except NeguError as err:
                return int(err.status)
            except Exception:
                return int(Status.PANIC)

        c_cb = _NATIVE_FN_TYPE(trampoline)
        c_fin = _FINALIZER_FN_TYPE(lambda _ptr: None)
        self._callbacks.append((c_cb, c_fin, callback))
        _check_status(
            self._lib,
            self._lib.negu_register_native(
                self._ptr, name.encode("utf-8"), arity, c_cb, None, c_fin
            ),
            self._ptr,
        )

    def interrupt_handle(self) -> InterruptHandle:
        ih = ctypes.c_void_p()
        _check_status(
            self._lib,
            self._lib.negu_interrupt_handle_new(self._ptr, ctypes.byref(ih)),
            self._ptr,
        )
        assert ih.value is not None
        return InterruptHandle(self._lib, ih.value)

    def close(self) -> None:
        if self._ptr is not None:
            self._lib.negu_context_free(self._ptr)
            self._ptr = None
            self._callbacks.clear()

    def __del__(self) -> None:
        self.close()

    def __enter__(self) -> "Context":
        return self

    def __exit__(self, *_: object) -> None:
        self.close()


__all__ = [
    "Context",
    "Engine",
    "ExecutionTier",
    "InterruptHandle",
    "Module",
    "NeguError",
    "Status",
    "Value",
    "ValueKind",
]
