package main

// The front of the slice is the least recently used resident.
func lookups(keys []int) []int {
	cache := make([]int, 0, 3)
	hits := make([]int, len(keys))
	for i, key := range keys {
		index := -1
		for j, resident := range cache {
			if resident == key {
				index = j
				break
			}
		}
		if index >= 0 {
			hits[i] = 1
			copy(cache[index:], cache[index+1:])
			cache[len(cache)-1] = key
			continue
		}
		if len(cache) == 3 {
			cache = cache[1:]
		}
		cache = append(cache, key)
	}
	return hits
}
