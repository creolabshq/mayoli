(module
  (memory (export "memory") 1)
  (table $table 1024 funcref)
  (func $nothing)
  (func (export "compute")
    (param i32 i32 i32 i32 i32 i32 i32 i32 i32) (result i64)
    (local $address i32) (local $number i64) (local $divisor i64)
    (local.set $divisor (i64.const 1000000007))
    (block $fill (block $table_fill (block $call (block $memory (block $divide
      (br_table $divide $memory $call $table_fill $fill (local.get 2)))
      (loop $again
        (local.set $number (i64.rem_s
          (i64.sub (local.get $number) (i64.const 4611686018427387905))
          (local.get $divisor)))
        (br $again)))
      (loop $again
        (local.set $address (i32.and
          (i32.add (local.get $address) (i32.const 28744)) (i32.const 65528)))
        (i64.store (local.get $address) (i64.load (local.get $address)))
        (br $again)))
      (loop $again (call $nothing) (br $again)))
      (loop $again
        (table.fill $table (i32.const 0) (ref.null func) (i32.const 1024))
        (br $again)))
    (loop $again
      (memory.copy (i32.const 0) (i32.const 32768) (i32.const 32768))
      (memory.fill (i32.const 0) (i32.const 97) (i32.const 65536))
      (br $again))
    (unreachable)))
