import 'dispatch.dart';

int enqueue(int depth) => depth <= 0 ? 0 : dispatch(depth - 1);
