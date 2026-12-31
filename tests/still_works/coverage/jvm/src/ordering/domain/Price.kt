package ordering.domain

fun price(won: Int): Int {
    if (won > 0) return won
    return 0
}
