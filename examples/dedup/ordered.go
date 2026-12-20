package main

func dedup(input []int) []int {
	if input == nil {
		return nil
	}
	result := make([]int, 0, len(input))
	seen := make(map[int]bool)
	for _, value := range input {
		if !seen[value] {
			seen[value] = true
			result = append(result, value)
		}
	}
	return result
}
