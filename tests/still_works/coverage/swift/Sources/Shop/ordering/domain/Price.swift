public func low() -> Int { 1 }; public func high() -> Int { 9 }
public func first<T>(_ all: [T]) -> T? { all.first }
public func doubled(_ all: [Int]) -> [Int] { all.map { $0 * 2 }.filter { $0 > 0 } }

public func unused() -> Int {
    0
}
