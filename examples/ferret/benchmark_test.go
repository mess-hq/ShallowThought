package main

import "testing"

// Compile this test only with a trusted, replayed artifact. It uses the
// evaluator's exact batches. The v1 assessor still owns all verdicts.
func BenchmarkStrings(b *testing.B) {
	c, err := readStringContract()
	if err != nil {
		b.Fatal(err)
	}
	batches, err := c.batches()
	if err != nil {
		b.Fatal(err)
	}
	for _, name := range []string{"mix", "short", "escape", "text", "repeat", "long"} {
		batch := batches[name]
		if len(batch) == 0 {
			b.Fatal("missing group", name)
		}
		b.Run(name, func(b *testing.B) {
			b.ReportAllocs()
			for b.Loop() {
				batch.run()
			}
		})
	}
}
