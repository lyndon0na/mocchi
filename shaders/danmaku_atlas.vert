#version 440

layout(location = 0) in vec2 a_position;
layout(location = 1) in vec2 a_texCoord;
layout(location = 2) in vec4 a_color;
layout(location = 3) in vec4 a_motion;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float u_time;
    float u_layoutWidth;
    float u_viewportWidth;
};

layout(location = 0) out vec2 v_texCoord;
layout(location = 1) out vec4 v_color;

void main()
{
    float start = a_motion.x;
    float end = a_motion.y;
    float speed = a_motion.z;
    if (u_time < start || u_time >= end) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        v_texCoord = vec2(0.0);
        v_color = vec4(0.0);
        return;
    }
    float layoutWidth = max(u_layoutWidth, 1.0);
    float viewportWidth = max(u_viewportWidth, 1.0);
    vec2 position;
    if (speed > 0.0) {
        float viewportSpeed = speed * viewportWidth / layoutWidth;
        position = vec2(
            a_position.x + viewportWidth + viewportSpeed * (start - u_time),
            a_position.y);
    } else {
        position = vec2(a_position.x + viewportWidth * 0.5, a_position.y);
    }
    gl_Position = qt_Matrix * vec4(position, 0.0, 1.0);
    v_texCoord = a_texCoord;
    v_color = a_color;
}
