cmake_minimum_required(VERSION 3.20)
project(assistant_moteur CXX C)
set(CMAKE_CXX_STANDARD 17)
add_subdirectory(${LLAMA} llama EXCLUDE_FROM_ALL)
add_executable(assistant-moteur moteur.cpp)
target_link_libraries(assistant-moteur PRIVATE llama)
# llama_batch_get_one : depreciee, mais la version est figee.
target_compile_options(assistant-moteur PRIVATE -Wno-deprecated-declarations)
