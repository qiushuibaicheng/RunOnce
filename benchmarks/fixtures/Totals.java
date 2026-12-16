import java.nio.file.*;
import java.math.BigDecimal;
class Totals {
    public static void main(String[] args) throws Exception {
        try (var lines = Files.lines(Path.of("amounts.txt"))) {
            System.out.println(lines.map(BigDecimal::new).reduce(BigDecimal.ZERO, BigDecimal::add));
        }
    }
}
