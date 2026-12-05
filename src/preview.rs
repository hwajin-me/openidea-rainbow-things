//! Sample files for the settings preview: every feature in one short file
//! per language.

/// The sample for a preview language, as (file extension, text).
pub(crate) fn sample(lang: &str) -> (&'static str, &'static str) {
    match lang {
        "kotlin" => ("kt", KOTLIN),
        "java" => ("java", JAVA),
        "rust" => ("rs", RUST),
        "go" => ("go", GO),
        "php" => ("php", PHP),
        "python" => ("py", PYTHON),
        "html" => ("html", HTML),
        _ => ("ts", TYPESCRIPT),
    }
}

const TYPESCRIPT: &str = r#"// Rainbow Things preview: change settings, this file updates.
const total = (items: Item[]) => items.map((item) => item.price * item.qty).reduce((a, b) => a + b, 0);

function render(user: User, orders: Map<string, Order[]>) {
    const name = user.name, email = user.email, count = orders.size;
    if (count > 0 && [1, 2, 3].includes(count)) {
        for (const [key, list] of orders) {
            const sum = total(list.flatMap((o) => o.items));
            log({ name, email, key, sum });

            notify(user, list, function (err) { if (err) { retry(() => send(list)); } });
        }
    }
    return { ok: ((count + 1) * 2) > [0][0] };
}
// 15 nesting levels, one color each:
const deep = f(((((((((((((((1)))))))))))))));
// Brackets in strings and comments stay plain: "( [ {" /* ) ] } */
   const misaligned = 1; // indent that is not a multiple of indentWidth
const unmatched = [1, 2);
const view = <div className="a"><span>{(x) => <b>{x}</b>}</span></div>;
"#;

const KOTLIN: &str = r#"// Rainbow Things preview: change settings, this file updates.
fun main() {
    val prices = listOf(1, 2, 3).map { x -> x * 2 }.filter(fun(y: Int): Boolean { return y > 2 })
    val names = mapOf("a" to listOf(1, 2), "b" to listOf(3))
    for ((key, values) in names) {
        values.forEach { value -> run { println("$key ${(value + prices.size) * 2}") } }

        if (values.isNotEmpty()) { println(values[0]) }
    }
}
"#;

const JAVA: &str = r#"// Rainbow Things preview: change settings, this file updates.
class Preview {
    static int total(List<Map<String, Integer>> rows) {
        return rows.stream().map(row -> row.get("qty") * (row.get("price") + 1)).reduce(0, (a, b) -> a + b);
    }

    void run(String name, int count) {
        if (count > 0) {
            for (int i = 0; i < count; i++) {
                list.forEach(item -> System.out.println(name + item + arr[i][0]));
            }
        }
    }
}
"#;

const RUST: &str = r#"// Rainbow Things preview: change settings, this file updates.
fn main() {
    let add = |a: i32, b: i32| a + b;
    let values: Vec<Vec<i32>> = (0..10).map(|x| vec![add(x, 1)]).filter(|v| v[0] % 2 == 0).collect();
    std::thread::spawn(move || match values.len() {
        0 => println!("none"),
        count => {
            for (index, value) in values.iter().enumerate() {
                println!("{index} {count} {:?}", ((value[0] + 1) * 2));
            }
        }
    });
}
"#;

const GO: &str = r#"// Rainbow Things preview: change settings, this file updates.
package main

func main() {
	values := map[string][]int{"a": {1, 2}, "b": {3}}
	total := func(xs []int) int { sum := 0; for _, x := range xs { sum += (x + 1) * 2 }; return sum }
	for key, list := range values {
		go func(name string) {
			if len(list) > 0 {
				println(name, total(list), list[0])
			}
		}(key)
	}
}
"#;

const PHP: &str = r#"<?php
// Rainbow Things preview: change settings, this file updates.
$double = fn($x) => $x * 2;
$rows = ['apples' => [1, 2], 'pears' => [3]];
foreach ($rows as $name => $values) {
    $sum = array_sum(array_map(function ($value) use ($double) { return $double(($value + 1) * 2); }, $values));
    if (count($values) > 0) {
        echo "{$name}: {$sum} {$values[0]}\n";
    }
}
"#;

const PYTHON: &str = r#"# Rainbow Things preview: change settings, this file updates.
def render(user, orders):
    name, email = user["name"], user["email"]
    for key, items in orders.items():
        total = sum(map(lambda item: (item["price"] + 1) * item["qty"], items))
        if total > 0:
            print({"name": name, "email": email, "key": key, "total": [total][0]})

    return [(name, email)]
"#;

const HTML: &str = r#"<!-- Rainbow Things preview: change settings, this file updates. -->
<html>
    <body>
        <div class="list">
            <ul>
                <li><a href="/one">One</a></li>
                <li><span>Two (<b>bold</b>)</span></li>
            </ul>
        </div>
    </body>
</html>
"#;
