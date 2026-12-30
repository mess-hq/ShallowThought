// One assigned block. No forecasts, case labels or project access.
package main

import (
	"encoding/json"
	"io"
	"os"
	"sort"
	"strconv"
)

type scan struct {
	ID           string
	Poll         int
	Valid        bool
	Bytes        uint64
	User, System *uint32
	Wall         int64
}

type block struct {
	Version, Cap int
	Expected     uint64
	Observations []scan
}

type ratio struct{ n, d int64 }

type pair struct {
	saved int64
	wall  ratio
}

func (s scan) cpu() int64 { return int64(*s.User) + int64(*s.System) }

func category(saved, goal int64, r ratio) int {
	if saved < goal {
		return 2
	}
	if 20*r.n > 21*r.d {
		return 1
	}
	return 0
}

// Each order has six pairs. Take the mean of the middle two ratios,
// never the ratio of the two means. Walls are bounded before multiplying.
func median(rows []pair) int {
	sort.Slice(rows, func(i, j int) bool { return rows[i].saved < rows[j].saved })
	saved := rows[2].saved + rows[3].saved
	sort.Slice(rows, func(i, j int) bool {
		a, b := rows[i].wall, rows[j].wall
		return a.n*b.d < b.n*a.d
	})
	a, b := rows[2].wall, rows[3].wall
	return category(saved, 40000, ratio{a.n*b.d + b.n*a.d, 2 * a.d * b.d})
}

func judge(b block) (int, [3]int) {
	var counts [3]int
	rows := b.Observations
	if b.Version != 1 || (b.Cap != 10 && b.Cap != 25) || b.Expected == 0 || len(rows) != 26 {
		return -1, counts
	}
	var orders [2][]pair
	for i := 0; i < 13; i++ {
		a, c := rows[2*i], rows[2*i+1]
		if a.ID != strconv.Itoa(2*i+1) || c.ID != strconv.Itoa(2*i+2) {
			return -1, counts
		}
		if i > 0 && i%2 == 0 {
			a, c = c, a
		}
		if a.Poll != 50 || c.Poll != b.Cap {
			return -1, counts
		}
		for _, r := range []scan{a, c} {
			if !r.Valid || r.Bytes != b.Expected || r.User == nil || r.System == nil ||
				r.Wall <= 0 || r.Wall > 10000000 {
				return -1, counts
			}
		}
		if i == 0 {
			continue
		}
		p := pair{a.cpu() - c.cpu(), ratio{c.Wall, a.Wall}}
		counts[category(p.saved, 20000, p.wall)]++
		orders[i%2] = append(orders[i%2], p)
	}
	for k, n := range counts {
		if n >= 10 && median(orders[0]) == k && median(orders[1]) == k {
			return k, counts
		}
	}
	return 3, counts
}

func main() {
	var b block
	data, err := io.ReadAll(io.LimitReader(os.Stdin, 4097))
	if err != nil || len(data) > 4096 || json.Unmarshal(data, &b) != nil {
		os.Exit(1)
	}
	result, counts := judge(b)
	ids := []string{}
	for _, r := range b.Observations {
		ids = append(ids, r.ID)
	}
	type obj = map[string]any
	checks := []obj{}
	for k, name := range []string{"block", "pass", "latency_miss", "insufficient", "inconclusive"} {
		state := "fails"
		if result < 0 {
			state = "blocked"
		} else if k == 0 || result+1 == k {
			state = "holds"
		}
		c := obj{"name": name, "observations": ids, "state": state}
		if k == 0 && result >= 0 {
			values := []obj{}
			for i, n := range counts {
				values = append(values, obj{"name": string("PLB"[i]), "value": n, "unit": "pairs"})
			}
			c["quantities"] = values
		}
		checks = append(checks, c)
	}
	if json.NewEncoder(os.Stdout).Encode(obj{"version": 1, "checks": checks}) != nil {
		os.Exit(1)
	}
}
