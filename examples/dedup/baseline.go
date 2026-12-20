package main

func dedup(input []int) []int {
	if input == nil {
		return nil
	}
	result := make([]int, 0, len(input))
next:
	for _, value := range input {
		for _, seen := range result {
			if value == seen {
				continue next
			}
		}
		result = append(result, value)
	}
	return result
}
