// Package negu proporciona enlaces oficiales en Go (cgo) sobre la ABI C estable
// `libnegu` (`negu.h` v1.3.0, operaciones hasta 1.2).
//
// Afinidad de hilo: cada Context queda vinculado al hilo del SO que lo creó.
// Las goroutines que creen y operen un Context deben invocar runtime.LockOSThread()
// antes de NewContext() y mantenerlo hasta Close().
package negu

/*
#include <stdlib.h>
#include "negu.h"

NeguStatus negu_go_register_native(
    NeguContext *ctx,
    const char *name,
    uint8_t arity,
    uintptr_t handle_id);
*/
import "C"

import (
	"errors"
	"fmt"
	"sync"
	"unsafe"
)

// ExecutionTier selecciona el nivel de ejecución del motor.
type ExecutionTier uint32

const (
	TierT0 ExecutionTier = C.NEGU_TIER_T0
	TierT1 ExecutionTier = C.NEGU_TIER_T1
)

// ValueKind identifica la variante Compact64 de un Value.
type ValueKind uint32

const (
	KindUndefined ValueKind = C.NEGU_VAL_UNDEFINED
	KindNull      ValueKind = C.NEGU_VAL_NULL
	KindBool      ValueKind = C.NEGU_VAL_BOOL
	KindNumber    ValueKind = C.NEGU_VAL_NUMBER
	KindString    ValueKind = C.NEGU_VAL_STRING
	KindObject    ValueKind = C.NEGU_VAL_OBJECT
	KindSymbol    ValueKind = C.NEGU_VAL_SYMBOL
	KindBigInt    ValueKind = C.NEGU_VAL_BIGINT
)

// StatusError representa un código de estado distinto de NEGU_OK.
type StatusError struct {
	Code    int
	Message string
}

func (e *StatusError) Error() string {
	if e.Message != "" {
		return fmt.Sprintf("negu error %d: %s", e.Code, e.Message)
	}
	return fmt.Sprintf("negu error %d", e.Code)
}

func statusErr(st C.NeguStatus, ctx *C.NeguContext) error {
	if st == C.NEGU_OK {
		return nil
	}
	msg := ""
	if ctx != nil {
		var buf C.NeguBuffer
		if C.negu_context_last_error(ctx, &buf) == C.NEGU_OK && buf.data != nil {
			msg = C.GoStringN((*C.char)(unsafe.Pointer(buf.data)), C.int(buf.len))
			C.negu_free_buffer(buf)
		}
	}
	return &StatusError{Code: int(st), Message: msg}
}

// Config configura límites y nivel de ejecución al crear un Engine.
type Config struct {
	InstructionBudget uint
	HeapLimitBytes    uint
	StackLimit        uint
	MaxJobs           uint
	MaxModules        uint
	ExecutionTier     ExecutionTier
	IcBudgetBytes     uint
}

// DefaultConfig devuelve la configuración por defecto reportada por `libnegu`.
func DefaultConfig() Config {
	dc := C.negu_config_default()
	return Config{
		InstructionBudget: uint(dc.instruction_budget),
		HeapLimitBytes:    uint(dc.heap_limit_bytes),
		StackLimit:        uint(dc.stack_limit),
		MaxJobs:           uint(dc.max_jobs),
		MaxModules:        uint(dc.max_modules),
		ExecutionTier:     ExecutionTier(dc.execution_tier),
		IcBudgetBytes:     uint(dc.ic_budget_bytes),
	}
}

// HeapStats contiene métricas puntuales del heap de un Context.
type HeapStats struct {
	AllocatedBytes uint64
	PeakBytes      uint64
	LiveObjects    uint64
	LiveStrings    uint64
	Collections    uint64
	BytesReclaimed uint64
	HandleCapacity uint64
	FreeHandles    uint64
}

// AbiVersion devuelve la versión empaquetada de la ABI C.
func AbiVersion() uint32 {
	return uint32(C.negu_abi_version())
}

// SupportsAbi12 indica si la biblioteca cargada expone los símbolos ABI 1.2.0.
func SupportsAbi12() bool {
	v := AbiVersion()
	major := v >> 24
	minor := (v >> 16) & 0xff
	return major > 1 || (major == 1 && minor >= 2)
}

// CompiledCapabilities refleja las capacidades compiladas en `libnegu` (ABI 1.2.0).
type CompiledCapabilities struct {
	AbiVersion      uint32
	DefaultProfile  uint32
	FixedHeapStatus uint32
	HasCompiler     bool
	HasNano         bool
	HasFull         bool
	HasDebug        bool
	HasIntl         bool
	HasFixedHandles bool
	HasAotHooks     bool
	HasT1           bool
	HasJit          bool
}

// ContextCapabilities refleja capacidades efectivas y presupuestos de un Context (ABI 1.2.0).
type ContextCapabilities struct {
	Profile           uint32
	ExecutionTier     ExecutionTier
	FixedHeapStatus   uint32
	ModernStdlib      bool
	HasCompilerEval   bool
	HasModules        bool
	HasIntl           bool
	HasDebugHook      bool
	HasObserver       bool
	HasClock          bool
	HasRandom         bool
	InstructionBudget uint64
	LastBudgetLeft    uint64
	IcBudgetBytes     uint64
	HeapLimitBytes    uint64
	StackLimit        uint64
	MaxJobs           uint64
	MaxModules        uint64
	InstalledPrograms uint64
}

// InstalledProgram es un handle generacional por valor de un programa instalado.
type InstalledProgram struct {
	ContextID  uint64
	Slot       uint32
	Generation uint32
}

// ErrorInfo describe estructuradamente el último error del contexto (ABI 1.2.0).
type ErrorInfo struct {
	Status    int
	Kind      uint32
	Resumable bool
	Message   string
}

// GetCompiledCapabilities consulta las capacidades compiladas de `libnegu`.
func GetCompiledCapabilities() (CompiledCapabilities, error) {
	if !SupportsAbi12() {
		return CompiledCapabilities{}, errors.New("negu: libnegu no expone ABI 1.2.0")
	}
	var raw C.NeguCompiledCapabilities
	raw.struct_size = C.uint32_t(unsafe.Sizeof(raw))
	if err := statusErr(C.negu_compiled_capabilities(&raw), nil); err != nil {
		return CompiledCapabilities{}, err
	}
	return CompiledCapabilities{
		AbiVersion:      uint32(raw.abi_version),
		DefaultProfile:  uint32(raw.default_profile),
		FixedHeapStatus: uint32(raw.fixed_heap_status),
		HasCompiler:     bool(raw.has_compiler),
		HasNano:         bool(raw.has_nano),
		HasFull:         bool(raw.has_full),
		HasDebug:        bool(raw.has_debug),
		HasIntl:         bool(raw.has_intl),
		HasFixedHandles: bool(raw.has_fixed_handles),
		HasAotHooks:     bool(raw.has_aot_hooks),
		HasT1:           bool(raw.has_t1),
		HasJit:          bool(raw.has_jit),
	}, nil
}

// Version devuelve la versión textual del motor.
func Version() string {
	return C.GoString(C.negu_version_string())
}

// HasCompiler indica si `libnegu` fue compilada con el feature `compiler`.
func HasCompiler() bool {
	return bool(C.negu_has_compiler())
}

// HasIntl indica si `libnegu` fue compilada con el feature aditivo `intl`.
func HasIntl() bool {
	return bool(C.negu_has_intl())
}

// Value transporta un valor Compact64 sin exponer direcciones del heap.
type Value struct {
	raw C.NeguValue
}

func Undefined() Value       { return Value{raw: C.negu_value_undefined()} }
func Null() Value            { return Value{raw: C.negu_value_null()} }
func BoolValue(v bool) Value { return Value{raw: C.negu_value_bool(C.bool(v))} }
func Int32Value(v int32) Value {
	return Value{raw: C.negu_value_int32(C.int32_t(v))}
}
func NumberValue(v float64) Value { return Value{raw: C.negu_value_number(C.double(v))} }

func (v Value) Kind() ValueKind {
	return ValueKind(C.negu_value_kind(v.raw))
}

func (v Value) AsBool() (bool, error) {
	var out C.bool
	if err := statusErr(C.negu_value_as_bool(v.raw, &out), nil); err != nil {
		return false, err
	}
	return bool(out), nil
}

func (v Value) AsNumber() (float64, error) {
	var out C.double
	if err := statusErr(C.negu_value_as_number(v.raw, &out), nil); err != nil {
		return 0, err
	}
	return float64(out), nil
}

// Engine es una configuración inmutable compartible entre hilos.
type Engine struct {
	ptr *C.NeguEngine
}

// NewEngine crea una instancia de Engine con la configuración indicada.
func NewEngine(cfg Config) (*Engine, error) {
	cc := C.negu_config_default()
	if cfg.InstructionBudget > 0 {
		cc.instruction_budget = C.size_t(cfg.InstructionBudget)
	}
	if cfg.HeapLimitBytes > 0 {
		cc.heap_limit_bytes = C.size_t(cfg.HeapLimitBytes)
	}
	if cfg.StackLimit > 0 {
		cc.stack_limit = C.size_t(cfg.StackLimit)
	}
	if cfg.MaxJobs > 0 {
		cc.max_jobs = C.size_t(cfg.MaxJobs)
	}
	if cfg.MaxModules > 0 {
		cc.max_modules = C.size_t(cfg.MaxModules)
	}
	cc.execution_tier = C.uint32_t(cfg.ExecutionTier)
	if cfg.IcBudgetBytes > 0 {
		cc.ic_budget_bytes = C.size_t(cfg.IcBudgetBytes)
	}
	var out *C.NeguEngine
	if err := statusErr(C.negu_engine_new(&cc, &out), nil); err != nil {
		return nil, err
	}
	return &Engine{ptr: out}, nil
}

// Close libera el Engine nativo.
func (e *Engine) Close() {
	if e != nil && e.ptr != nil {
		C.negu_engine_free(e.ptr)
		e.ptr = nil
	}
}

// Compile compila código fuente JS a bytes `.nbc`.
func (e *Engine) Compile(source string, stripDebug bool) ([]byte, error) {
	if e == nil || e.ptr == nil {
		return nil, errors.New("negu: Engine cerrado")
	}
	cs := C.CString(source)
	defer C.free(unsafe.Pointer(cs))
	var buf C.NeguBuffer
	if err := statusErr(C.negu_compile_nbc(e.ptr, cs, C.size_t(len(source)), C.bool(stripDebug), &buf), nil); err != nil {
		return nil, err
	}
	defer C.negu_free_buffer(buf)
	return C.GoBytes(unsafe.Pointer(buf.data), C.int(buf.len)), nil
}

// Module representa bytecode `.nbc` verificado e inmutable compartible entre hilos.
type Module struct {
	ptr *C.NeguModule
}

// LoadNbc verifica y carga un módulo `.nbc`.
func (e *Engine) LoadNbc(bytes []byte) (*Module, error) {
	if e == nil || e.ptr == nil {
		return nil, errors.New("negu: Engine cerrado")
	}
	if len(bytes) == 0 {
		return nil, errors.New("negu: bytecode vacío")
	}
	var out *C.NeguModule
	st := C.negu_module_load_nbc(e.ptr, (*C.uint8_t)(unsafe.Pointer(&bytes[0])), C.size_t(len(bytes)), &out)
	if err := statusErr(st, nil); err != nil {
		return nil, err
	}
	return &Module{ptr: out}, nil
}

// Close libera el Module nativo.
func (m *Module) Close() {
	if m != nil && m.ptr != nil {
		C.negu_module_free(m.ptr)
		m.ptr = nil
	}
}

// NativeFunc es un callback en Go invocable desde JavaScript.
type NativeFunc func(ctx *Context, thisVal Value, args []Value) (Value, error)

type cbEntry struct {
	ctx *Context
	fn  NativeFunc
}

var (
	cbMu     sync.Mutex
	cbNextID uintptr = 1
	cbTable          = map[uintptr]*cbEntry{}
)

//export neguGoTrampoline
func neguGoTrampoline(_ *C.NeguContext, thisVal C.NeguValue, argsPtr *C.NeguValue, argc C.size_t, handleID C.uintptr_t, outResult *C.NeguValue) C.NeguStatus {
	cbMu.Lock()
	entry := cbTable[uintptr(handleID)]
	cbMu.Unlock()
	if entry == nil || entry.fn == nil {
		return C.NEGU_ERR_INVALID_ARG
	}
	var args []Value
	n := int(argc)
	if n > 0 && argsPtr != nil {
		slice := unsafe.Slice(argsPtr, n)
		args = make([]Value, n)
		for i, a := range slice {
			args[i] = Value{raw: a}
		}
	}
	res, err := entry.fn(entry.ctx, Value{raw: thisVal}, args)
	if err != nil {
		return C.NEGU_ERR_EXCEPTION
	}
	if outResult != nil {
		*outResult = res.raw
	}
	return C.NEGU_OK
}

//export neguGoFinalizer
func neguGoFinalizer(handleID C.uintptr_t) {
	cbMu.Lock()
	delete(cbTable, uintptr(handleID))
	cbMu.Unlock()
}

// InterruptHandle permite cancelar de forma thread-safe un Context.
type InterruptHandle struct {
	ptr *C.NeguInterruptHandle
}

func (h *InterruptHandle) Interrupt() {
	if h != nil && h.ptr != nil {
		C.negu_interrupt(h.ptr)
	}
}

func (h *InterruptHandle) Clear() {
	if h != nil && h.ptr != nil {
		C.negu_interrupt_clear(h.ptr)
	}
}

func (h *InterruptHandle) IsInterrupted() bool {
	if h == nil || h.ptr == nil {
		return false
	}
	return bool(C.negu_is_interrupted(h.ptr))
}

func (h *InterruptHandle) Close() {
	if h != nil && h.ptr != nil {
		C.negu_interrupt_handle_free(h.ptr)
		h.ptr = nil
	}
}

// Context es una instancia aislada vinculada estrictamente al hilo que la creó.
// Usa runtime.LockOSThread() antes de invocar Engine.NewContext().
type Context struct {
	ptr *C.NeguContext
}

// NewContext crea un nuevo Context aislado. Requiere runtime.LockOSThread().
func (e *Engine) NewContext() (*Context, error) {
	if e == nil || e.ptr == nil {
		return nil, errors.New("negu: Engine cerrado")
	}
	var out *C.NeguContext
	if err := statusErr(C.negu_context_new(e.ptr, &out), nil); err != nil {
		return nil, err
	}
	return &Context{ptr: out}, nil
}

// Close libera el Context nativo y sus finalizadores asociados.
func (c *Context) Close() error {
	if c == nil || c.ptr == nil {
		return nil
	}
	st := C.negu_context_free(c.ptr)
	if st != C.NEGU_OK {
		return statusErr(st, c.ptr)
	}
	c.ptr = nil
	return nil
}

// Eval compila y ejecuta código fuente JS.
func (c *Context) Eval(source string) (Value, error) {
	if c == nil || c.ptr == nil {
		return Undefined(), errors.New("negu: Context cerrado")
	}
	cs := C.CString(source)
	defer C.free(unsafe.Pointer(cs))
	var out C.NeguValue
	if err := statusErr(C.negu_eval(c.ptr, cs, C.size_t(len(source)), &out), c.ptr); err != nil {
		return Undefined(), err
	}
	return Value{raw: out}, nil
}

// RunModule ejecuta un Module `.nbc` verificado.
func (c *Context) RunModule(mod *Module) (Value, error) {
	if c == nil || c.ptr == nil || mod == nil || mod.ptr == nil {
		return Undefined(), errors.New("negu: Context o Module cerrado")
	}
	var out C.NeguValue
	if err := statusErr(C.negu_run_module(c.ptr, mod.ptr, &out), c.ptr); err != nil {
		return Undefined(), err
	}
	return Value{raw: out}, nil
}

// NewString crea un valor string en el heap de este Context.
func (c *Context) NewString(s string) (Value, error) {
	if c == nil || c.ptr == nil {
		return Undefined(), errors.New("negu: Context cerrado")
	}
	cs := C.CString(s)
	defer C.free(unsafe.Pointer(cs))
	var out C.NeguValue
	if err := statusErr(C.negu_value_string(c.ptr, cs, C.size_t(len(s)), &out), c.ptr); err != nil {
		return Undefined(), err
	}
	return Value{raw: out}, nil
}

// ToString formatea cualquier Value usando ToString ECMAScript.
func (c *Context) ToString(v Value) (string, error) {
	if c == nil || c.ptr == nil {
		return "", errors.New("negu: Context cerrado")
	}
	var buf C.NeguBuffer
	if err := statusErr(C.negu_value_to_string(c.ptr, v.raw, &buf), c.ptr); err != nil {
		return "", err
	}
	defer C.negu_free_buffer(buf)
	return C.GoStringN((*C.char)(unsafe.Pointer(buf.data)), C.int(buf.len)), nil
}

// RegisterNative expone un callback Go en el objeto global.
func (c *Context) RegisterNative(name string, arity uint8, fn NativeFunc) error {
	if c == nil || c.ptr == nil {
		return errors.New("negu: Context cerrado")
	}
	cbMu.Lock()
	id := cbNextID
	cbNextID++
	cbTable[id] = &cbEntry{ctx: c, fn: fn}
	cbMu.Unlock()

	cn := C.CString(name)
	defer C.free(unsafe.Pointer(cn))
	st := C.negu_go_register_native(c.ptr, cn, C.uint8_t(arity), C.uintptr_t(id))
	if st != C.NEGU_OK {
		cbMu.Lock()
		delete(cbTable, id)
		cbMu.Unlock()
		return statusErr(st, c.ptr)
	}
	return nil
}

// GlobalGet lee una variable global.
func (c *Context) GlobalGet(name string) (Value, error) {
	if c == nil || c.ptr == nil {
		return Undefined(), errors.New("negu: Context cerrado")
	}
	cn := C.CString(name)
	defer C.free(unsafe.Pointer(cn))
	var out C.NeguValue
	if err := statusErr(C.negu_global_get(c.ptr, cn, &out), c.ptr); err != nil {
		return Undefined(), err
	}
	return Value{raw: out}, nil
}

// GlobalSet escribe una variable global.
func (c *Context) GlobalSet(name string, val Value) error {
	if c == nil || c.ptr == nil {
		return errors.New("negu: Context cerrado")
	}
	cn := C.CString(name)
	defer C.free(unsafe.Pointer(cn))
	return statusErr(C.negu_global_set(c.ptr, cn, val.raw), c.ptr)
}

// PollJobs drena hasta maxJobs microtareas en orden FIFO.
func (c *Context) PollJobs(maxJobs uint) (uint, error) {
	if c == nil || c.ptr == nil {
		return 0, errors.New("negu: Context cerrado")
	}
	var executed C.size_t
	if err := statusErr(C.negu_poll_jobs(c.ptr, C.size_t(maxJobs), &executed), c.ptr); err != nil {
		return 0, err
	}
	return uint(executed), nil
}

// PendingJobs consulta cuántas microtareas esperan en cola.
func (c *Context) PendingJobs() (uint, error) {
	if c == nil || c.ptr == nil {
		return 0, errors.New("negu: Context cerrado")
	}
	var pending C.size_t
	if err := statusErr(C.negu_pending_jobs(c.ptr, &pending), c.ptr); err != nil {
		return 0, err
	}
	return uint(pending), nil
}

// Stats devuelve estadísticas del heap.
func (c *Context) Stats() (HeapStats, error) {
	if c == nil || c.ptr == nil {
		return HeapStats{}, errors.New("negu: Context cerrado")
	}
	var raw C.NeguHeapStats
	raw.struct_size = C.uint32_t(unsafe.Sizeof(raw))
	if err := statusErr(C.negu_context_heap_stats(c.ptr, &raw), c.ptr); err != nil {
		return HeapStats{}, err
	}
	return HeapStats{
		AllocatedBytes: uint64(raw.allocated_bytes),
		PeakBytes:      uint64(raw.peak_bytes),
		LiveObjects:    uint64(raw.live_objects),
		LiveStrings:    uint64(raw.live_strings),
		Collections:    uint64(raw.collections),
		BytesReclaimed: uint64(raw.bytes_reclaimed),
		HandleCapacity: uint64(raw.handle_capacity),
		FreeHandles:    uint64(raw.free_handles),
	}, nil
}

// CollectGarbage ejecuta un ciclo explícito de GC.
func (c *Context) CollectGarbage() (uint64, error) {
	if c == nil || c.ptr == nil {
		return 0, errors.New("negu: Context cerrado")
	}
	var reclaimed C.size_t
	if err := statusErr(C.negu_gc_collect(c.ptr, &reclaimed), c.ptr); err != nil {
		return 0, err
	}
	return uint64(reclaimed), nil
}

// NewInterruptHandle crea un manejador thread-safe para interrumpir el contexto.
func (c *Context) NewInterruptHandle() (*InterruptHandle, error) {
	if c == nil || c.ptr == nil {
		return nil, errors.New("negu: Context cerrado")
	}
	var out *C.NeguInterruptHandle
	if err := statusErr(C.negu_interrupt_handle_new(c.ptr, &out), c.ptr); err != nil {
		return nil, err
	}
	return &InterruptHandle{ptr: out}, nil
}

// Capabilities consulta capacidades efectivas y presupuestos del Context (ABI 1.2.0).
func (c *Context) Capabilities() (ContextCapabilities, error) {
	if c == nil || c.ptr == nil {
		return ContextCapabilities{}, errors.New("negu: Context cerrado")
	}
	if !SupportsAbi12() {
		return ContextCapabilities{}, errors.New("negu: libnegu no expone ABI 1.2.0")
	}
	var raw C.NeguContextCapabilities
	raw.struct_size = C.uint32_t(unsafe.Sizeof(raw))
	if err := statusErr(C.negu_context_capabilities(c.ptr, &raw), c.ptr); err != nil {
		return ContextCapabilities{}, err
	}
	return ContextCapabilities{
		Profile:           uint32(raw.profile),
		ExecutionTier:     ExecutionTier(raw.execution_tier),
		FixedHeapStatus:   uint32(raw.fixed_heap_status),
		ModernStdlib:      bool(raw.modern_stdlib),
		HasCompilerEval:   bool(raw.has_compiler_eval),
		HasModules:        bool(raw.has_modules),
		HasIntl:           bool(raw.has_intl),
		HasDebugHook:      bool(raw.has_debug_hook),
		HasObserver:       bool(raw.has_observer),
		HasClock:          bool(raw.has_clock),
		HasRandom:         bool(raw.has_random),
		InstructionBudget: uint64(raw.instruction_budget),
		LastBudgetLeft:    uint64(raw.last_budget_left),
		IcBudgetBytes:     uint64(raw.ic_budget_bytes),
		HeapLimitBytes:    uint64(raw.heap_limit_bytes),
		StackLimit:        uint64(raw.stack_limit),
		MaxJobs:           uint64(raw.max_jobs),
		MaxModules:        uint64(raw.max_modules),
		InstalledPrograms: uint64(raw.installed_programs),
	}, nil
}

// InstallModule instala un Module en el Context y devuelve un handle generacional (ABI 1.2.0).
func (c *Context) InstallModule(mod *Module) (InstalledProgram, error) {
	if c == nil || c.ptr == nil || mod == nil || mod.ptr == nil {
		return InstalledProgram{}, errors.New("negu: Context o Module cerrado")
	}
	if !SupportsAbi12() {
		return InstalledProgram{}, errors.New("negu: libnegu no expone ABI 1.2.0")
	}
	var raw C.NeguInstalledProgram
	if err := statusErr(C.negu_module_install(c.ptr, mod.ptr, &raw), c.ptr); err != nil {
		return InstalledProgram{}, err
	}
	return InstalledProgram{
		ContextID:  uint64(raw.context_id),
		Slot:       uint32(raw.slot),
		Generation: uint32(raw.generation),
	}, nil
}

// Invoke ejecuta un InstalledProgram previamente instalado (ABI 1.2.0).
func (c *Context) Invoke(prog InstalledProgram) (Value, error) {
	if c == nil || c.ptr == nil {
		return Undefined(), errors.New("negu: Context cerrado")
	}
	raw := C.NeguInstalledProgram{
		context_id: C.uint64_t(prog.ContextID),
		slot:       C.uint32_t(prog.Slot),
		generation: C.uint32_t(prog.Generation),
	}
	var out C.NeguValue
	if err := statusErr(C.negu_program_invoke(c.ptr, raw, &out), c.ptr); err != nil {
		return Undefined(), err
	}
	return Value{raw: out}, nil
}

// Uninstall desinstala un InstalledProgram previamente instalado (ABI 1.2.0).
func (c *Context) Uninstall(prog InstalledProgram) error {
	if c == nil || c.ptr == nil {
		return errors.New("negu: Context cerrado")
	}
	raw := C.NeguInstalledProgram{
		context_id: C.uint64_t(prog.ContextID),
		slot:       C.uint32_t(prog.Slot),
		generation: C.uint32_t(prog.Generation),
	}
	return statusErr(C.negu_program_uninstall(c.ptr, raw), c.ptr)
}

// LastErrorInfo devuelve el detalle estructurado del último error (ABI 1.2.0).
func (c *Context) LastErrorInfo() (ErrorInfo, error) {
	if c == nil || c.ptr == nil {
		return ErrorInfo{}, errors.New("negu: Context cerrado")
	}
	var raw C.NeguErrorInfo
	raw.struct_size = C.uint32_t(unsafe.Sizeof(raw))
	if err := statusErr(C.negu_context_last_error_info(c.ptr, &raw), c.ptr); err != nil {
		return ErrorInfo{}, err
	}
	msg := ""
	if raw.message.data != nil {
		msg = C.GoStringN((*C.char)(unsafe.Pointer(raw.message.data)), C.int(raw.message.len))
		C.negu_free_buffer(raw.message)
	}
	return ErrorInfo{
		Status:    int(raw.status),
		Kind:      uint32(raw.kind),
		Resumable: raw.resumable != 0,
		Message:   msg,
	}, nil
}

// ClearError limpia el registro de error estructurado del Context (ABI 1.2.0).
func (c *Context) ClearError() error {
	if c == nil || c.ptr == nil {
		return errors.New("negu: Context cerrado")
	}
	return statusErr(C.negu_context_clear_error(c.ptr), c.ptr)
}
