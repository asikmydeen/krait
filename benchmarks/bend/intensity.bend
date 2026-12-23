import Base

def intensity(pixel: U32) -> U32:
  +green = U32.and(U32.div(pixel, 256), 255)
  U32.mul(green, green)

def pack(a: U32, b: U32, c: U32, d: U32) -> U32:
  lo = U32.add(a, U32.mul(b, 256))
  hi = U32.add(c, U32.mul(d, 256))
  U32.add(lo, U32.mul(hi, 65536))

# Reverse accumulator keeps the traversal tail recursive.
def pixels(xs: List<&2, U32>, acc: List<&2, U32>) -> List<&2, U32>:
  match xs:
    case []:
      List.reverse(&2, U32, acc)
    case a<>b<>c<>d<>rest:
      +y = intensity(pack(a, b, c, d))
      pixels(rest, 0<>0<>U32.div(y, 256)<>U32.and(y, 255)<>acc)
    case tail:
      []

def finish(pair: File & Result<&1, &1, U32 & String, Unit>) -> IO(Unit):
  (file, status) = pair
  do IO<Unit>:
    done : Unit <- IO.pass(Unit, status)
    File.close(file)

def convert(pair: File & Result<&1, &1, U32 & String, List<&2, U32>>) -> IO(Unit):
  (file, status) = pair
  do IO<Unit>:
    bytes : List<&2, U32> <- IO.pass(List<&2, U32>, status)
    closed : Unit <- File.close(file)
    out : File <- IO.try(File, File.open("output.bin", "w"))
    result : File & Result<&1, &1, U32 & String, Unit> <-
      File.write_bytes(out, pixels(bytes, []))
    finish(result)

def main() -> IO(Unit):
  do IO<Unit>:
    file : File <- IO.try(File, File.open("input.bin", "r"))
    pair : File & Result<&1, &1, U32 & String, List<&2, U32>> <-
      File.read_bytes(file, 4194304)
    convert(pair)
