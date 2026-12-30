# Where you unpacked https://github.com/WebAssembly/wasi-sdk/releases
WASI_SDK ?= /opt/wasi-sdk

CXXFLAGS = --target=wasm32-wasip2 -std=c++20 -O2 -Wall -fno-exceptions
# A component without a main function, with 8 MB of stack instead of 64 KB
LDFLAGS = -mexec-model=reactor -Wl,--strip-all,-z,stack-size=8388608

solver.wasm: solver.cpp glue.cpp solver.h $(wildcard bindings/*)
	$(WASI_SDK)/bin/clang --target=wasm32-wasip2 -O2 -c bindings/mapf_solver.c -o bindings.o
	$(WASI_SDK)/bin/clang++ $(CXXFLAGS) $(LDFLAGS) solver.cpp glue.cpp bindings.o bindings/mapf_solver_component_type.o -o $@
	rm bindings.o
