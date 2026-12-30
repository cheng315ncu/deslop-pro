#include "api.hpp"
#include "../queue/api.hpp"

namespace demo { int dispatch(int depth) { return depth <= 0 ? 0 : enqueue(depth - 1); } }
