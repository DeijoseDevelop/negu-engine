package main

import (
	"fmt"
	"os"
	"runtime"
	"time"

	"github.com/negu-engine/negu-go"
)

func check(cond bool, msg string) {
	if !cond {
		fmt.Fprintln(os.Stderr, "FALLO:", msg)
		os.Exit(1)
	}
}

func main() {
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()

	cfg := negu.DefaultConfig()
	cfg.InstructionBudget = 50_000_000
	eng, err := negu.NewEngine(cfg)
	check(err == nil, fmt.Sprintf("NewEngine: %v", err))
	defer eng.Close()

	ctx, err := eng.NewContext()
	check(err == nil, fmt.Sprintf("NewContext: %v", err))
	defer ctx.Close()

	if negu.SupportsAbi12() {
		cc, err := negu.GetCompiledCapabilities()
		check(err == nil && cc.AbiVersion == negu.AbiVersion(), "compiled_capabilities")
		ctxc, err := ctx.Capabilities()
		check(err == nil && ctxc.InstructionBudget == uint64(cfg.InstructionBudget), "context_capabilities")
	}

	nbc, err := eng.Compile("globalThis.sum = (globalThis.sum || 0) + 21; globalThis.sum;", true)
	check(err == nil, fmt.Sprintf("Compile: %v", err))
	mod, err := eng.LoadNbc(nbc)
	check(err == nil, fmt.Sprintf("LoadNbc: %v", err))
	prog, err := ctx.InstallModule(mod)
	check(err == nil, fmt.Sprintf("InstallModule: %v", err))
	mod.Close()

	v1, err := ctx.Invoke(prog)
	check(err == nil, "Invoke 1")
	n1, err := v1.AsNumber()
	check(err == nil && n1 == 21, "Invoke 1 value")
	v2, err := ctx.Invoke(prog)
	check(err == nil, "Invoke 2")
	n2, err := v2.AsNumber()
	check(err == nil && n2 == 42, "Invoke 2 value")

	ih, err := ctx.NewInterruptHandle()
	check(err == nil, "NewInterruptHandle")
	defer ih.Close()
	done := make(chan struct{})
	go func() {
		time.Sleep(20 * time.Millisecond)
		ih.Interrupt()
		close(done)
	}()
	_, err = ctx.Eval("try { while (true) {} } catch (e) { 1; }")
	<-done
	stErr, ok := err.(*negu.StatusError)
	check(ok && stErr.Code == 9, fmt.Sprintf("esperaba NEGU_ERR_INTERRUPTED, recibí %v", err))
	ih.Clear()

	v, err := ctx.Eval("20 + 22;")
	check(err == nil, "Eval recuperación")
	n, err := v.AsNumber()
	check(err == nil && n == 42, "valor recuperación")

	check(ctx.Uninstall(prog) == nil, "Uninstall")
	fmt.Println("go_lifecycle: ok")
}
