package negu

import (
	"errors"
	"runtime"
	"testing"
)

func TestEvalBytecodeCallbacksPromisesAndGC(t *testing.T) {
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()

	if AbiVersion() != ((1 << 24) | (1 << 16)) {
		t.Fatalf("ABI inesperada: 0x%x", AbiVersion())
	}
	if !HasCompiler() {
		t.Fatalf("se esperaba compiler habilitado")
	}
	_ = HasIntl()
	_ = Version()

	cfg := DefaultConfig()
	cfg.InstructionBudget = 500_000
	cfg.ExecutionTier = TierT1
	eng, err := NewEngine(cfg)
	if err != nil {
		t.Fatalf("NewEngine: %v", err)
	}
	defer eng.Close()

	nbc, err := eng.Compile("20 + 22;", true)
	if err != nil {
		t.Fatalf("Compile: %v", err)
	}
	mod, err := eng.LoadNbc(nbc)
	if err != nil {
		t.Fatalf("LoadNbc: %v", err)
	}
	defer mod.Close()

	ctx, err := eng.NewContext()
	if err != nil {
		t.Fatalf("NewContext: %v", err)
	}

	v, err := ctx.RunModule(mod)
	if err != nil {
		t.Fatalf("RunModule: %v", err)
	}
	n, err := v.AsNumber()
	if err != nil || n != 42 {
		t.Fatalf("esperaba 42, recibí %v (err=%v)", n, err)
	}

	if err := ctx.RegisterNative("mulAdd", 3, func(_ *Context, _ Value, args []Value) (Value, error) {
		a, _ := args[0].AsNumber()
		b, _ := args[1].AsNumber()
		c, _ := args[2].AsNumber()
		return NumberValue(a*b + c), nil
	}); err != nil {
		t.Fatalf("RegisterNative: %v", err)
	}

	res, err := ctx.Eval("mulAdd(6, 6, 6);")
	if err != nil {
		t.Fatalf("Eval mulAdd: %v", err)
	}
	if rn, _ := res.AsNumber(); rn != 42 {
		t.Fatalf("esperaba 42 desde callback Go, recibí %v", rn)
	}

	if _, err := ctx.Eval("var out = 0; Promise.resolve(7).then(x => { out = x * 6; });"); err != nil {
		t.Fatalf("Eval Promise: %v", err)
	}
	if pending, _ := ctx.PendingJobs(); pending == 0 {
		t.Fatalf("se esperaban jobs pendientes antes de PollJobs")
	}
	if _, err := ctx.PollJobs(100); err != nil {
		t.Fatalf("PollJobs: %v", err)
	}
	outV, err := ctx.GlobalGet("out")
	if err != nil {
		t.Fatalf("GlobalGet: %v", err)
	}
	if on, _ := outV.AsNumber(); on != 42 {
		t.Fatalf("esperaba out=42 tras PollJobs, recibí %v", on)
	}

	if _, err := ctx.CollectGarbage(); err != nil {
		t.Fatalf("CollectGarbage: %v", err)
	}
	stats, err := ctx.Stats()
	if err != nil || stats.Collections == 0 {
		t.Fatalf("Stats inválidas: %+v (err=%v)", stats, err)
	}
	ih, err := ctx.NewInterruptHandle()
	if err != nil {
		t.Fatalf("NewInterruptHandle: %v", err)
	}
	defer ih.Close()
	ih.Interrupt()
	if !ih.IsInterrupted() {
		t.Fatalf("se esperaba IsInterrupted() == true")
	}
	ih.Clear()

	// NewString, ToString y GlobalSet.
	sVal, err := ctx.NewString("hola-go")
	if err != nil {
		t.Fatalf("NewString: %v", err)
	}
	if err := ctx.GlobalSet("saludo", sVal); err != nil {
		t.Fatalf("GlobalSet: %v", err)
	}
	gotS, err := ctx.Eval("saludo + '!';")
	if err != nil {
		t.Fatalf("Eval saludo: %v", err)
	}
	str, err := ctx.ToString(gotS)
	if err != nil || str != "hola-go!" {
		t.Fatalf("esperaba 'hola-go!', recibí %q (err=%v)", str, err)
	}

	// Propagación de error JS como *StatusError.
	_, err = ctx.Eval("throw new TypeError('fallo-go');")
	var stErr *StatusError
	if !errors.As(err, &stErr) {
		t.Fatalf("se esperaba *StatusError, recibí %v", err)
	}

	// Ejecución con TierT0.
	cfg0 := DefaultConfig()
	cfg0.ExecutionTier = TierT0
	eng0, err := NewEngine(cfg0)
	if err != nil {
		t.Fatalf("NewEngine T0: %v", err)
	}
	defer eng0.Close()
	ctx0, err := eng0.NewContext()
	if err != nil {
		t.Fatalf("NewContext T0: %v", err)
	}
	v0, err := ctx0.Eval("19 + 23;")
	if err != nil {
		t.Fatalf("Eval T0: %v", err)
	}
	if n0, err := v0.AsNumber(); err != nil || n0 != 42 {
		t.Fatalf("esperaba 42 en T0, recibí %v (err=%v)", n0, err)
	}
	if err := ctx0.Close(); err != nil {
		t.Fatalf("Close T0: %v", err)
	}

	// Al cerrar ctx, el finalizador C libera la entrada en cbTable.
	if err := ctx.Close(); err != nil {
		t.Fatalf("Close: %v", err)
	}
	cbMu.Lock()
	leaked := len(cbTable)
	cbMu.Unlock()
	if leaked != 0 {
		t.Fatalf("fuga en cbTable tras Close: %d entradas", leaked)
	}
}
