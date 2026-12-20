package main

import "sort"

func dedup(input []int) []int {
	if input == nil {
		return nil
	}
	seen := make(map[int]bool)
	for _, value := range input {
		seen[value] = true
	}
	result := make([]int, 0, len(seen))
	for value := range seen {
		result = append(result, value)
	}
	sort.Ints(result)
	return result
}
