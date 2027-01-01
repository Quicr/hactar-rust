
.PHONY: run-sim build build-A flash flash-A build-mgmt flash-mgmt run-mgmt test doc clean cov all

all: build-ev19 build-mgmt build-A build-sim test doc

run-sim:
	cargo run --bin ui --features bsp/board-sim,ui/std,ui/exit


build-ev19:
	cd crates/ui ; cargo build --bin ui --features bsp/board-hactar19 --target=thumbv7em-none-eabihf --verbose
	arm-none-eabi-objcopy -O binary target/thumbv7em-none-eabihf/debug/ui target/thumbv7em-none-eabihf/debug/ui.bin
	arm-none-eabi-objcopy -O ihex target/thumbv7em-none-eabihf/debug/ui target/thumbv7em-none-eabihf/debug/ui.hex

build-A:
	cd crates/ui ; cargo build --bin ui --features bsp/board-blinkA --target=thumbv7em-none-eabihf --verbose

build-mgmt:
	cd crates/mgmt; cargo build --bin mgmt --features hal/stm32f072 --target=thumbv6m-none-eabi  --verbose

build-sim:
	cargo run --bin ui --features bsp/board-sim,ui/std,ui/exit


flash-ev19-dev:
	cd crates/ui ; cargo flash --chip STM32F405RG --bin ui --features bsp/board-hactar19 --target=thumbv7em-none-eabihf

flash-ev19:
	cd crates/ui ; cargo flash --chip STM32F405RG --release --bin ui --features bsp/board-hactar19 --target=thumbv7em-none-eabihf

flash-A:
	cd crates/ui ; cargo flash --chip STM32F405RG --bin ui --features bsp/board-blinkA --target=thumbv7em-none-eabihf

flash-mgmt:
	cd crates/mgmt; cargo flash --chip STM32F072CB --bin mgmt --features hal/stm32f072 --target=thumbv6m-none-eabi --release


run-mgmt:
	echo run "openocd -f crates/mgmt/openocd.cfg" in background
	echo run something like "screen /dev/tty.usbserial-120 115200" in another window
	echo do "cd crates/mgmt; cargo run --bin mgmt --features hal/stm32f072 --target=thumbv6m-none-eabi  --verbose"

run-ev19:
	echo run "openocd -f crates/ui/openocd.cfg" in background
	echo run something like "cd ~/src/link/ctl ;  cargo run " in another window
	echo do "cd crates/ui; cargo run --bin ui --features bsp/board-hactar19 --target=thumbv7em-none-eabihf --verbose"

test:
	cargo test --workspace --lib --tests --bin ui  --features bsp/board-sim,ui/std,ui/exit  -- --test-threads=1
	cargo test --workspace --doc  --features bsp/board-sim,ui/std,ui/exit  -- --test-threads=1


doc:
	cargo doc --workspace --features bsp/board-sim,ui/std,ui/exit


clean:
	cargo clean


cov:
	cargo llvm-cov --workspace --lib --tests --bin ui --features bsp/board-sim,ui/std,ui/exit  -- --test-threads=1

format:
	cargo fmt -p ui mgmt hal bsp
