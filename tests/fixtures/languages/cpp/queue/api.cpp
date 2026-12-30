#include "api.hpp"
#include "../dispatch/api.hpp"

namespace demo { int enqueue(int depth) { return depth <= 0 ? 0 : dispatch(depth - 1); } }
