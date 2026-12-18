
.PHONY: run-sim build build-A build-debug debug flash flash-A build-mgmt flash-mgmt run-mgmt test doc clean cov all

OPENOCD ?= openocd
OPENOCD_CONFIG ?= crates/ui/openocd.cfg

all: build build-mgmt test doc 

run-sim:
	cargo run --bin ui --no-default-features --features bsp/board-sim,hal/stm32f405,hal/std,bsp/std,ui/std,ui/exit


build:
	cd crates/ui ; cargo build --bin ui --no-default-features --features bsp/board-hactar19,hal/stm32f405 --target=thumbv7em-none-eabihf --verbose
	arm-none-eabi-objcopy -O binary target/thumbv7em-none-eabihf/debug/ui target/thumbv7em-none-eabihf/debug/ui.bin
	arm-none-eabi-objcopy -O ihex target/thumbv7em-none-eabihf/debug/ui target/thumbv7em-none-eabihf/debug/ui.hex

build-A:
	cd crates/ui ; cargo build --bin ui --no-default-features --features bsp/board-blinkA,hal/stm32f405 --target=thumbv7em-none-eabihf --verbose

build-debug:
	cd crates/ui && cargo build --bin ui --no-default-features --features bsp/board-hactar19,hal/stm32f405 --target=thumbv7em-none-eabihf --profile hardware-debug

# Keep OpenOCD running for Neovim/GDB, with firmware flashed and halted at reset.
debug: build-debug
	$(OPENOCD) -f "$(OPENOCD_CONFIG)" -c 'init; reset halt; program target/thumbv7em-none-eabihf/hardware-debug/ui verify; reset halt'


flash: build
	st-flash --format ihex write target/thumbv7em-none-eabihf/debug/ui.hex
#cd crates/ui ; cargo flash --chip STM32F405RG --bin ui --no-default-features --features bsp/board-hactar19,hal/stm32f405 --target=thumbv7em-none-eabihf

flash-A:
	cd crates/ui ; cargo flash --chip STM32F405RG --bin ui --no-default-features --features bsp/board-blinkA,hal/stm32f405 --target=thumbv7em-none-eabihf


build-mgmt:
	cd crates/mgmt; cargo build --bin mgmt --no-default-features --features hal/stm32f072 --target=thumbv6m-none-eabi  --verbose


flash-mgmt:
	cd crates/mgmt; cargo flash --chip STM32F072CB --bin mgmt --no-default-features --features hal/stm32f072 --target=thumbv6m-none-eabi --release


run-mgmt:
	echo run "openocd -f crates/mgmt/openocd.cfg" in background
	echo run something like "screen /dev/tty.usbserial-120 115200" in another window
	echo do "cd crates/mgmt; cargo run --bin mgmt --features hal/stm32f072 --target=thumbv6m-none-eabi  --verbose"


test:
	cargo test --workspace --lib --tests --bin ui  --no-default-features --features bsp/board-sim,hal/stm32f405,hal/std,ui/std,ui/exit  -- --test-threads=1
	cargo test --workspace --doc  --no-default-features --features bsp/board-sim,hal/stm32f405,hal/std,ui/std,ui/exit  -- --test-threads=1


doc:
	cargo doc --workspace --no-default-features --features bsp/board-sim,hal/stm32f405,hal/std,ui/std,ui/exit


clean:
	cargo clean


cov:
	cargo llvm-cov --workspace --lib --tests --bin ui --no-default-features --features bsp/board-sim,hal/stm32f405,hal/std,ui/std,ui/exit  -- --test-threads=1
